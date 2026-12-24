//! Windows sandbox: a process in an AppContainer, which reads and writes only
//! what was granted to it, without network, inside a job that kills everything
//! it started.
//!
//! One profile serves every run. What a run may open follows capabilities, one
//! for the workspace and one for Agion's own folders: a grant is written once
//! on a folder, then found there by the next runs.

use std::collections::{BTreeMap, HashMap};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::ExitStatusExt;
use std::path::Path;
use std::process::ExitStatus;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{LocalFree, SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, WAIT_OBJECT_0};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, GetNamedSecurityInfoW, SetEntriesInAclW, SetNamedSecurityInfoW, EXPLICIT_ACCESS_W, GRANT_ACCESS,
    SE_FILE_OBJECT, TRUSTEE_IS_SID, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName, GetAppContainerFolderPath,
};
use windows_sys::Win32::Security::{
    DeleteAce, EqualSid, FreeSid, GetAce, GetLengthSid, GetSidIdentifierAuthority, GetSidSubAuthority,
    GetSidSubAuthorityCount, ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, INHERITED_ACE, INHERIT_ONLY_ACE,
    NO_INHERITANCE, PSID, SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_PROCESS_MEMORY,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess, InitializeProcThreadAttributeList, OpenProcess,
    UpdateProcThreadAttribute, WaitForSingleObject, CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT,
    EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION, PROCESS_SYNCHRONIZE, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

const PROFILE: &str = "agion.sandbox";
/// Read and run.
pub const READ: u32 = 0x0012_00A9;
/// Read, write, run and delete, but not change the permissions.
pub const MODIFY: u32 = 0x0013_01BF;

const MAX_MEMORY: usize = 2 << 30;
const MAX_PROCESSES: u32 = 32;

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// A SID in memory of its own, aligned as Windows expects.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Sid(Vec<u32>);

impl Sid {
    /// SAFETY: `sid` must point to a valid SID.
    unsafe fn copy(sid: PSID) -> Self {
        let len = GetLengthSid(sid) as usize;
        let mut words = vec![0u32; len.div_ceil(4)];
        std::ptr::copy_nonoverlapping(sid.cast::<u8>(), words.as_mut_ptr().cast(), len);
        Self(words)
    }

    /// The capability called `name`: Windows makes its SID from the SHA-256 of
    /// the name in upper case, and any program may use one of its own.
    pub fn capability(name: &str) -> Self {
        use sha2::Digest;
        let name: Vec<u8> = name.to_uppercase().encode_utf16().flat_map(u16::to_le_bytes).collect();
        let hash = sha2::Sha256::digest(name);
        // Revision 1, ten parts, authority 15, then 3 (capability) and 1024 (by name).
        let mut words = vec![u32::from_le_bytes([1, 10, 0, 0]), u32::from_le_bytes([0, 0, 0, 15]), 3, 1024];
        words.extend(hash.chunks_exact(4).map(|part| u32::from_le_bytes([part[0], part[1], part[2], part[3]])));
        Self(words)
    }

    fn as_ptr(&self) -> PSID {
        self.0.as_ptr().cast_mut().cast()
    }
}

/// Identity of Agion's sandbox, created the first time.
fn package() -> io::Result<Sid> {
    let name = wide(PROFILE);
    let mut sid = null_mut();
    // SAFETY: the strings end with a zero; the SID returned is copied then freed.
    unsafe {
        let made = CreateAppContainerProfile(name.as_ptr(), name.as_ptr(), name.as_ptr(), null(), 0, &mut sid);
        const ALREADY_EXISTS: i32 = 0x8007_00B7_u32 as i32;
        let done = if made == ALREADY_EXISTS { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid) } else { made };
        if done < 0 || sid.is_null() {
            return Err(io::Error::from_raw_os_error(done & 0xFFFF));
        }
        let copy = Sid::copy(sid);
        FreeSid(sid);
        Ok(copy)
    }
}

/// Memory returned by a Windows call, freed with LocalFree.
struct Local(*mut core::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: allocated by the call that filled it, freed once; null is fine.
        unsafe { LocalFree(self.0) };
    }
}

/// Whether a program of this user goes by this SID. The profile of a run of
/// Agion 0.2 that crashed (« agion-<pid>-… ») does not count, and is deleted.
fn in_use(sid: PSID) -> bool {
    let (mut text, mut folder) = (null_mut(), null_mut());
    // SAFETY: `sid` is valid; both strings end with a zero and are freed as documented.
    unsafe {
        if ConvertSidToStringSidW(sid, &mut text) == 0 {
            return true;
        }
        let _text = Local(text.cast());
        if GetAppContainerFolderPath(text, &mut folder) < 0 {
            return false;
        }
        let len = (0..).take_while(|at| *folder.add(*at) != 0).count();
        // …\\Packages\\<name>\\AC
        let path = std::path::PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(folder, len)));
        CoTaskMemFree(folder.cast());
        let name = path.parent().and_then(Path::file_name).unwrap_or_default();
        if !name.to_string_lossy().starts_with("agion-") {
            return true;
        }
        DeleteAppContainerProfile(wide(name).as_ptr());
        false
    }
}

/// Up to 0.2, each run granted access to an identity of its own and left it on
/// every file. Those are recognised by their rights and their missing profile.
/// SAFETY: `sid` must point to a valid SID.
unsafe fn left_behind(sid: PSID, rights: u32, known: &mut HashMap<Sid, bool>) -> bool {
    const ALL: u32 = 0x001F_01FF;
    if !matches!(rights, ALL | READ)
        || (*GetSidIdentifierAuthority(sid)).Value != [0, 0, 0, 0, 0, 15]
        || *GetSidSubAuthorityCount(sid) != 8
        || *GetSidSubAuthority(sid, 0) != 2
    {
        return false;
    }
    *known.entry(Sid::copy(sid)).or_insert_with(|| !in_use(sid))
}

/// Gives `sid` these rights on one file or folder, unless it has them, and
/// removes what old versions left there. Without `sid`, only the latter.
/// Returns whether something was removed.
fn grant_one(path: &Path, sid: Option<&Sid>, rights: u32, is_dir: bool, known: &mut HashMap<Sid, bool>) -> io::Result<bool> {
    let name = wide(path);
    let checked = |code: u32| if code == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(code as i32)) };
    // SAFETY: the list lives in the descriptor, freed at the end; the indexes
    // stay under its count, and entries are read according to their type.
    unsafe {
        let (mut list, mut descriptor): (*mut ACL, _) = (null_mut(), null_mut());
        checked(GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut list,
            null_mut(),
            &mut descriptor,
        ))?;
        let _descriptor = Local(descriptor);
        // A disk without permissions (FAT, exFAT).
        if list.is_null() {
            return Ok(false);
        }
        let (mut granted, mut cleaned, mut index) = (sid.is_none(), false, 0);
        while index < u32::from((*list).AceCount) {
            let mut entry = null_mut();
            if GetAce(list, index, &mut entry) == 0 {
                return Err(io::Error::last_os_error());
            }
            let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
            let flags = u32::from((*entry).Header.AceFlags);
            const ALLOWED: u8 = 0;
            if (*entry).Header.AceType == ALLOWED {
                let holder: PSID = (std::ptr::addr_of_mut!((*entry).SidStart)).cast();
                if flags & INHERITED_ACE == 0 && left_behind(holder, (*entry).Mask, known) {
                    DeleteAce(list, index);
                    cleaned = true;
                    continue;
                }
                granted |= flags & INHERIT_ONLY_ACE == 0
                    && (*entry).Mask & rights == rights
                    && sid.is_some_and(|sid| EqualSid(holder, sid.as_ptr()) != 0);
            }
            index += 1;
        }
        if granted && !cleaned {
            return Ok(false);
        }
        let mut merged = Local(null_mut());
        if let Some(sid) = sid.filter(|_| !granted) {
            let mut access: EXPLICIT_ACCESS_W = std::mem::zeroed();
            access.grfAccessPermissions = rights;
            access.grfAccessMode = GRANT_ACCESS;
            access.grfInheritance = if is_dir { SUB_CONTAINERS_AND_OBJECTS_INHERIT } else { NO_INHERITANCE };
            access.Trustee = TRUSTEE_W { TrusteeForm: TRUSTEE_IS_SID, ptstrName: sid.as_ptr().cast(), ..std::mem::zeroed() };
            let mut new = null_mut();
            checked(SetEntriesInAclW(1, &access, list, &mut new))?;
            merged.0 = new.cast();
            list = new;
        }
        checked(SetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), list, null()))?;
        Ok(cleaned)
    }
}

/// Gives `sid` these rights on a folder and all it holds. Folders pass them on
/// to what is created inside; what was moved in kept its own permissions, so
/// everything is looked at, but written only when needed.
pub fn grant(root: &Path, sid: &Sid, rights: u32) -> io::Result<()> {
    let mut known = HashMap::new();
    // Old versions also opened the folder above a program's.
    if let Some(parent) = root.parent() {
        if grant_one(parent, None, 0, true, &mut known).unwrap_or(false) {
            inside(parent, None, 0, &mut known);
        }
    }
    grant_one(root, Some(sid), rights, true, &mut known)?;
    inside(root, Some(sid), rights, &mut known);
    Ok(())
}

/// `grant_one` on all that a folder holds.
fn inside(root: &Path, sid: Option<&Sid>, rights: u32, known: &mut HashMap<Sid, bool>) {
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            // Not through a link or a junction: code in the sandbox could make
            // one to be given the folder it points to.
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_symlink() {
                continue;
            }
            // A file held or owned by someone else stays closed to the sandbox.
            let _ = grant_one(&entry.path(), sid, rights, kind.is_dir(), known);
            if kind.is_dir() {
                folders.push(entry.path());
            }
        }
    }
}

/// A process in the sandbox. Dropping it kills all it started.
pub struct Child {
    process: OwnedHandle,
    job: OwnedHandle,
    pub stdout: Option<File>,
    pub stderr: Option<File>,
}

impl Child {
    /// How the process ended, or None if it still runs after `limit`.
    pub fn wait(&self, limit: Duration) -> io::Result<Option<ExitStatus>> {
        let process = self.process.as_raw_handle();
        let mut code = 0;
        // SAFETY: the handle is open as long as self.
        unsafe {
            if WaitForSingleObject(process, limit.as_millis().min(u128::from(u32::MAX - 1)) as u32) != WAIT_OBJECT_0 {
                return Ok(None);
            }
            if GetExitCodeProcess(process, &mut code) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(Some(ExitStatus::from_raw(code)))
    }

    pub fn kill(&self) {
        // SAFETY: the handle is open as long as self.
        unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
    }
}

/// A process started outside the sandbox and all it starts from then on, to end
/// in one go: taskkill ends them one by one, and cmd has the time to go on with
/// the next part of `a & b`. What it leaves behind at a normal end lives on.
pub struct Group(OwnedHandle);

impl Group {
    /// `process` is an open handle to a process that has just started.
    pub fn of(process: HANDLE) -> io::Result<Group> {
        // Nothing may leave it: Git Bash takes the Windows programs it runs out
        // of a job that lets it, and they would outlive the Stop button.
        let job = job(0, 0, 0)?;
        // SAFETY: both handles are open during the call.
        match unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(Group(job)),
        }
    }

    /// Returns once they are gone, or after a second: until then Windows keeps
    /// their files and their folder locked.
    pub fn kill(&self) {
        let job = self.0.as_raw_handle();
        // The process ids, after a header of two u32 that fill one usize.
        let mut list = [0usize; 257];
        // SAFETY: the job is open as long as self; `list` is passed with its
        // size; each process handle is owned at once and open while waited for.
        unsafe {
            let size = std::mem::size_of_val(&list) as u32;
            QueryInformationJobObject(job, JobObjectBasicProcessIdList, list.as_mut_ptr().cast(), size, null_mut());
            let open = |id: &usize| {
                let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, *id as u32);
                (!process.is_null()).then(|| OwnedHandle::from_raw_handle(process))
            };
            let processes: Vec<OwnedHandle> = list[1..].iter().take_while(|id| **id != 0).filter_map(open).collect();
            TerminateJobObject(job, 1);
            let end = Instant::now() + Duration::from_secs(1);
            for process in processes {
                let left = end.saturating_duration_since(Instant::now());
                WaitForSingleObject(process.as_raw_handle(), left.as_millis() as u32);
            }
        }
    }
}

/// `processes` and `memory` count only with their flag.
fn job(flags: u32, processes: u32, memory: usize) -> io::Result<OwnedHandle> {
    // SAFETY: the handle is owned at once; `limits` is a plain structure passed
    // with its size.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = flags;
        limits.BasicLimitInformation.ActiveProcessLimit = processes;
        limits.ProcessMemoryLimit = memory;
        let size = std::mem::size_of_val(&limits) as u32;
        if SetInformationJobObject(job.as_raw_handle(), JobObjectExtendedLimitInformation, std::ptr::addr_of!(limits).cast(), size) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

fn inheritable(handle: &impl AsRawHandle) -> io::Result<HANDLE> {
    let handle = handle.as_raw_handle();
    // SAFETY: the caller holds the handle open.
    match unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(handle),
    }
}

/// Our end, then the child's.
fn pipe() -> io::Result<(File, OwnedHandle)> {
    let (mut read, mut write) = (null_mut(), null_mut());
    // SAFETY: both handles are owned at once.
    unsafe {
        if CreatePipe(&mut read, &mut write, null(), 0) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((File::from_raw_handle(read), OwnedHandle::from_raw_handle(write)))
    }
}

/// An argument as the C runtime reads it back.
fn quoted(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut out = String::from('"');
    let mut slashes = 0;
    for c in arg.chars() {
        // Backslashes count double before a quote, the closing one included.
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out + &"\\".repeat(slashes) + "\""
}

/// Agion's environment with `changes`, sorted as Windows wants it.
fn environment(changes: &[(String, String)]) -> Vec<u16> {
    let changes = changes.iter().map(|(key, value)| (OsString::from(key), OsString::from(value)));
    let all: BTreeMap<String, (OsString, OsString)> =
        std::env::vars_os().chain(changes).map(|(key, value)| (key.to_string_lossy().to_uppercase(), (key, value))).collect();
    let mut block = Vec::new();
    for (_, (mut line, value)) in all.into_iter().filter(|(name, _)| name != "AGION_API_KEY") {
        line.push("=");
        line.push(value);
        block.extend(wide(line));
    }
    block.push(0);
    block
}

/// Starts `program` in the sandbox, with the rights given to `capabilities`.
pub fn spawn(program: &Path, args: &[String], cwd: &Path, envs: &[(String, String)], capabilities: &[Sid]) -> io::Result<Child> {
    let package = package()?;
    // Closes with everything in it; limits what one run may take.
    let job = job(
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_PROCESS_MEMORY,
        MAX_PROCESSES,
        MAX_MEMORY,
    )?;
    let (stdout, child_out) = pipe()?;
    let (stderr, child_err) = pipe()?;
    let nothing = File::open("NUL")?;
    let handles = [inheritable(&nothing)?, inheritable(&child_out)?, inheritable(&child_err)?];
    let jobs = [job.as_raw_handle()];

    const ENABLED: u32 = 4; // SE_GROUP_ENABLED
    let mut held: Vec<SID_AND_ATTRIBUTES> =
        capabilities.iter().map(|sid| SID_AND_ATTRIBUTES { Sid: sid.as_ptr(), Attributes: ENABLED }).collect();
    let security = SECURITY_CAPABILITIES {
        AppContainerSid: package.as_ptr(),
        Capabilities: held.as_mut_ptr(),
        CapabilityCount: held.len() as u32,
        Reserved: 0,
    };

    let program_name = wide(program);
    let mut line = quoted(&program.to_string_lossy());
    for arg in args {
        line = line + " " + &quoted(arg);
    }
    let mut line = wide(line);
    let (cwd, block) = (wide(cwd), environment(envs));

    // SAFETY: all that the attributes point to (security, handles, jobs) lives
    // until the process is created; the list has the size Windows asked for and
    // is deleted once; the handles returned are owned at once.
    unsafe {
        let mut size = 0;
        InitializeProcThreadAttributeList(null_mut(), 3, 0, &mut size);
        let mut memory = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
        let list = memory.as_mut_ptr().cast();
        if InitializeProcThreadAttributeList(list, 3, 0, &mut size) == 0 {
            return Err(io::Error::last_os_error());
        }
        let attributes: [(u32, *const core::ffi::c_void, usize); 3] = [
            (PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, std::ptr::addr_of!(security).cast(), std::mem::size_of_val(&security)),
            (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles.as_ptr().cast(), std::mem::size_of_val(&handles)),
            (PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_ptr().cast(), std::mem::size_of_val(&jobs)),
        ];
        let set = attributes
            .iter()
            .all(|(kind, value, size)| UpdateProcThreadAttribute(list, 0, *kind as usize, *value, *size, null_mut(), null()) != 0);
        let mut startup: STARTUPINFOEXW = std::mem::zeroed();
        startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        [startup.StartupInfo.hStdInput, startup.StartupInfo.hStdOutput, startup.StartupInfo.hStdError] = handles;
        startup.lpAttributeList = list;
        let mut started: PROCESS_INFORMATION = std::mem::zeroed();
        let created = set
            && CreateProcessW(
                program_name.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
                block.as_ptr().cast(),
                cwd.as_ptr(),
                std::ptr::addr_of!(startup).cast(),
                &mut started,
            ) != 0;
        let error = io::Error::last_os_error();
        DeleteProcThreadAttributeList(list);
        if !created {
            return Err(error);
        }
        drop(OwnedHandle::from_raw_handle(started.hThread));
        let process = OwnedHandle::from_raw_handle(started.hProcess);
        Ok(Child { process, job, stdout: Some(stdout), stderr: Some(stderr) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rights of each allowed entry that is `sid`'s, and the total of entries.
    fn entries(path: &Path, sid: &Sid) -> (Vec<u32>, usize) {
        let name = wide(path);
        unsafe {
            let (mut list, mut descriptor): (*mut ACL, _) = (null_mut(), null_mut());
            let code = GetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut list, null_mut(), &mut descriptor);
            assert_eq!(code, 0);
            let _descriptor = Local(descriptor);
            let count = u32::from((*list).AceCount);
            let mut found = Vec::new();
            for index in 0..count {
                let mut entry = null_mut();
                GetAce(list, index, &mut entry);
                let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
                if EqualSid((std::ptr::addr_of_mut!((*entry).SidStart)).cast(), sid.as_ptr()) != 0 {
                    found.push((*entry).Mask);
                }
            }
            (found, count as usize)
        }
    }

    #[test]
    fn grants_once_and_removes_what_old_versions_left() {
        let (above, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let root = &above.path().join("racine");
        std::fs::create_dir_all(root.join("sous")).unwrap();
        std::fs::write(root.join("sous/a.txt"), "a").unwrap();
        std::fs::write(elsewhere.path().join("prive.txt"), "x").unwrap();
        // As 0.2 did: an identity without profile, on every file.
        let old = Sid(vec![u32::from_le_bytes([1, 8, 0, 0]), u32::from_le_bytes([0, 0, 0, 15]), 2, 1, 2, 3, 4, 5, 6, 7]);
        grant(above.path(), &old, 0x001F_01FF).unwrap();
        assert!(!entries(&root.join("sous/a.txt"), &old).0.is_empty());
        // Another program's rights are not Agion's to remove.
        let other = Sid::capability("autre programme");
        grant_one(&root.join("sous/a.txt"), Some(&other), READ, false, &mut HashMap::new()).unwrap();
        let link = root.join("lien");
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(elsewhere.path()).output().unwrap();
        assert!(made.status.success());

        let sid = Sid::capability("agion.essai");
        for _ in 0..3 {
            grant(root, &sid, MODIFY).unwrap();
        }
        for file in [root.to_path_buf(), root.join("sous"), root.join("sous/a.txt")] {
            assert!(entries(above.path(), &old).0.is_empty());
            assert!(entries(&file, &old).0.is_empty(), "{file:?}");
            assert_eq!(entries(&file, &sid).0, [MODIFY], "{file:?}");
        }
        assert_eq!(entries(&root.join("sous/a.txt"), &other).0, [READ]);
        // Nothing went through the junction.
        for file in [elsewhere.path().to_path_buf(), elsewhere.path().join("prive.txt")] {
            assert!(entries(&file, &sid).0.is_empty() && entries(&file, &old).0.is_empty(), "{file:?}");
        }
        // A file moved in keeps its permissions: the next run opens it.
        std::fs::rename(elsewhere.path().join("prive.txt"), root.join("arrive.txt")).unwrap();
        assert!(entries(&root.join("arrive.txt"), &sid).0.is_empty());
        grant(root, &sid, MODIFY).unwrap();
        let after = entries(&root.join("arrive.txt"), &sid);
        assert!(!after.0.is_empty());
        grant(root, &sid, MODIFY).unwrap();
        assert_eq!(entries(&root.join("arrive.txt"), &sid), after);
        std::fs::remove_dir(link).unwrap();
    }

    #[test]
    fn arguments_and_capabilities_are_written_as_windows_reads_them() {
        assert_eq!(quoted("-u"), "-u");
        assert_eq!(quoted(r"C:\a b\"), r#""C:\a b\\""#);
        assert_eq!(quoted(r#"dit "oui""#), r#""dit \"oui\"""#);
        assert_eq!(quoted(""), "\"\"");
        // A documented one: lpacCom is S-1-15-3-1024-2405443489-…
        assert_eq!(Sid::capability("lpacCom").0[4], 2405443489);
    }
}
