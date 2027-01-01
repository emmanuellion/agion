use super::*;

/// Rights of each allowed entry that is `sid`'s, and the total of entries.
fn entries(path: &Path, sid: &Sid) -> (Vec<u32>, usize) {
    let name = wide(path);
    unsafe {
        let (mut list, mut descriptor): (*mut ACL, _) = (null_mut(), null_mut());
        let code = GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut list,
            null_mut(),
            &mut descriptor,
        );
        assert_eq!(code, 0);
        let _descriptor = Local(descriptor);
        let count = u32::from((*list).AceCount);
        let mut found = Vec::new();
        for index in 0..count {
            let mut entry = null_mut();
            GetAce(list, index, &mut entry);
            let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
            if EqualSid(
                (std::ptr::addr_of_mut!((*entry).SidStart)).cast(),
                sid.as_ptr(),
            ) != 0
            {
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
    let old = Sid(vec![
        u32::from_le_bytes([1, 8, 0, 0]),
        u32::from_le_bytes([0, 0, 0, 15]),
        2,
        1,
        2,
        3,
        4,
        5,
        6,
        7,
    ]);
    grant(above.path(), &old, 0x001F_01FF).unwrap();
    assert!(!entries(&root.join("sous/a.txt"), &old).0.is_empty());
    // Another program's rights are not Agion's to remove.
    let other = Sid::capability("autre programme");
    grant_one(
        &root.join("sous/a.txt"),
        Some(&other),
        READ,
        false,
        &mut HashMap::new(),
    )
    .unwrap();
    let link = root.join("lien");
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(elsewhere.path())
        .output()
        .unwrap();
    assert!(made.status.success());

    let sid = Sid::capability("agion.essai");
    for _ in 0..3 {
        grant(root, &sid, MODIFY).unwrap();
    }
    for file in [
        root.to_path_buf(),
        root.join("sous"),
        root.join("sous/a.txt"),
    ] {
        assert!(entries(above.path(), &old).0.is_empty());
        assert!(entries(&file, &old).0.is_empty(), "{file:?}");
        assert_eq!(entries(&file, &sid).0, [MODIFY], "{file:?}");
    }
    assert_eq!(entries(&root.join("sous/a.txt"), &other).0, [READ]);
    // Nothing went through the junction.
    for file in [
        elsewhere.path().to_path_buf(),
        elsewhere.path().join("prive.txt"),
    ] {
        assert!(
            entries(&file, &sid).0.is_empty() && entries(&file, &old).0.is_empty(),
            "{file:?}"
        );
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
