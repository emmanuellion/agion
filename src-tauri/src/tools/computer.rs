//! `computer`: the mouse and the keyboard of the user's computer, for the
//! programs that no other tool reaches. Off by default. Every action answers
//! with a new picture of the main screen, in whose pixels the next one is given.

use serde_json::{json, Value};

#[cfg(windows)]
use super::opt_str;
use super::{str_arg, ToolContext};

/// Width of the picture: most models shrink a larger one by themselves, and
/// their coordinates would then be those of an image we do not know.
const WIDTH: i32 = 1280;

/// A number, written with or without decimals.
#[cfg(windows)]
fn i64_arg(args: &Value, name: &str) -> Option<i64> {
    args[name].as_f64().map(|number| number as i64)
}

/// Whether an action only looks.
pub fn looks(action: &str) -> bool {
    action == "look"
}

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let action = str_arg(args, "action")?;
    if !looks(&action) {
        let args = args.clone();
        let done = action.clone();
        tokio::task::spawn_blocking(move || act(&done, &args))
            .await
            .map_err(|e| format!("action interrompue : {e}"))??;
        // The program needs a moment to draw what the action changed.
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    }
    let file = super::image::new_preview_dir(ctx)?.join("ecran.png");
    let request = json!({"action": "capture", "target": file.to_string_lossy(), "all_screens": false, "width": WIDTH});
    let taken = super::python::own_script(
        ctx,
        include_str!("image_tools.py"),
        &request,
        std::time::Duration::from_secs(60),
    )
    .await
    .map_err(|error| {
        format!(
            "{} : {error}",
            if looks(&action) {
                "capture impossible"
            } else {
                "action faite, mais capture impossible"
            }
        )
    })?;
    let mut value = super::image::view(ctx, &json!({"path": file.to_string_lossy()}))?;
    value["done"] = json!(action);
    value["width"] = taken["width"].clone();
    value["height"] = taken["height"].clone();
    value["note"] =
        json!("L'écran est joint juste après ce résultat. Donne x et y en pixels de cette image.");
    Ok(value)
}

#[cfg(not(windows))]
fn act(_action: &str, _args: &Value) -> Result<(), String> {
    Err("le contrôle de la souris et du clavier n'existe que sous Windows : seule l'action look marche ici".into())
}

#[cfg(windows)]
fn act(action: &str, args: &Value) -> Result<(), String> {
    windows::act(action, args)
}

/// A point of the picture, on the screen it shows.
#[cfg_attr(not(windows), allow(dead_code))]
fn on_screen(x: i64, y: i64, screen: (i32, i32)) -> Result<(i32, i32), String> {
    let scale = f64::from(screen.0) / f64::from(screen.0.min(WIDTH));
    let point = ((x as f64 + 0.5) * scale, (y as f64 + 0.5) * scale);
    if x < 0 || y < 0 || point.0 >= f64::from(screen.0) || point.1 >= f64::from(screen.1) {
        return Err(format!("le point ({x}, {y}) est hors de l'image"));
    }
    Ok((point.0 as i32, point.1 as i32))
}

#[cfg(windows)]
mod windows {
    use super::*;
    use windows_sys::Win32::Foundation::{HWND, POINT};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId,
        WindowFromPoint, GA_ROOT, SM_CXSCREEN, SM_CYSCREEN,
    };

    pub fn act(action: &str, args: &Value) -> Result<(), String> {
        let (down, up) = match opt_str(args, "button").as_deref() {
            Some("right") => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            Some("middle") => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        };
        match action {
            "move" => go(point(args, "x", "y")?),
            "click" | "double_click" => {
                go(point(args, "x", "y")?)?;
                for _ in 0..if action == "click" { 1 } else { 2 } {
                    send(&[mouse(down, 0), mouse(up, 0)])?;
                }
                Ok(())
            }
            "drag" => {
                let (from, to) = (point(args, "x", "y")?, point(args, "to_x", "to_y")?);
                go(from)?;
                send(&[mouse(down, 0)])?;
                // Programs follow a hand, not a jump.
                let moved = (1..=10).try_for_each(|step| {
                    pause(20);
                    go_anywhere((
                        from.0 + (to.0 - from.0) * step / 10,
                        from.1 + (to.1 - from.1) * step / 10,
                    ))
                });
                // Let go whatever happened: a button left down would hold the user's mouse.
                let released = send(&[mouse(up, 0)]);
                moved.and(released)
            }
            "scroll" => {
                go(point(args, "x", "y")?)?;
                let notches = i64_arg(args, "amount").unwrap_or(-3).clamp(-50, 50) as i32;
                send(&[mouse(MOUSEEVENTF_WHEEL, notches * 120)])
            }
            "type" => {
                let text = str_arg(args, "text")?;
                if text.chars().count() > 5_000 {
                    return Err(
                        "texte trop long (5 000 caractères) : passe par le presse-papiers".into(),
                    );
                }
                for unit in text.replace("\r\n", "\n").encode_utf16() {
                    // Checked each time: the user may come back to Agion meanwhile.
                    not_agion(unsafe { GetForegroundWindow() })?;
                    match unit {
                        0x0A => press(&[VK_RETURN])?,
                        0x09 => press(&[VK_TAB])?,
                        _ => send(&[
                            key(0, unit, KEYEVENTF_UNICODE),
                            key(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
                        ])?,
                    }
                    pause(2);
                }
                Ok(())
            }
            "key" => {
                not_agion(unsafe { GetForegroundWindow() })?;
                press(&keys(&str_arg(args, "keys")?)?)
            }
            other => Err(format!("action inconnue : {other}")),
        }
    }

    fn pause(ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }

    fn screen() -> (i32, i32) {
        unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
    }

    fn point(args: &Value, x: &str, y: &str) -> Result<(i32, i32), String> {
        let read = |name: &str| i64_arg(args, name).ok_or(format!("{name} manque"));
        on_screen(read(x)?, read(y)?, screen())
    }

    /// The agent never touches Agion: it could approve its own requests there.
    fn not_agion(window: HWND) -> Result<(), String> {
        let mut process = 0;
        unsafe {
            // The page is drawn by another process: only the window around it is ours.
            let root = GetAncestor(window, GA_ROOT);
            GetWindowThreadProcessId(if root.is_null() { window } else { root }, &mut process);
        }
        if process == std::process::id() {
            return Err("c'est la fenêtre d'Agion, interdite à ce tool : mets d'abord une autre fenêtre devant".into());
        }
        Ok(())
    }

    fn go(at: (i32, i32)) -> Result<(), String> {
        not_agion(unsafe { WindowFromPoint(POINT { x: at.0, y: at.1 }) })?;
        go_anywhere(at)?;
        pause(30);
        Ok(())
    }

    fn go_anywhere(at: (i32, i32)) -> Result<(), String> {
        let (width, height) = screen();
        let mut moved = mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, 0);
        // The whole screen goes from 0 to 65535, whatever its size.
        moved.Anonymous.mi.dx = ((f64::from(at.0) + 0.5) * 65536.0 / f64::from(width)) as i32;
        moved.Anonymous.mi.dy = ((f64::from(at.1) + 0.5) * 65536.0 / f64::from(height)) as i32;
        send(&[moved])
    }

    fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
        let mi = MOUSEINPUT {
            dx: 0,
            dy: 0,
            mouseData: data as _,
            dwFlags: flags,
            time: 0,
            dwExtraInfo: 0,
        };
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi },
        }
    }

    fn key(code: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
        let ki = KEYBDINPUT {
            wVk: code,
            wScan: scan,
            dwFlags: flags,
            time: 0,
            dwExtraInfo: 0,
        };
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki },
        }
    }

    /// Presses the keys in order, then lets them go in the other.
    fn press(codes: &[VIRTUAL_KEY]) -> Result<(), String> {
        // The arrows and their neighbours: without it, they are those of the number pad.
        let flags = |code: VIRTUAL_KEY| {
            if matches!(code, 0x21..=0x28 | 0x2D | 0x2E | 0x5B) {
                KEYEVENTF_EXTENDEDKEY
            } else {
                0
            }
        };
        let down = codes.iter().map(|code| key(*code, 0, flags(*code)));
        let up = codes
            .iter()
            .rev()
            .map(|code| key(*code, 0, flags(*code) | KEYEVENTF_KEYUP));
        send(&down.chain(up).collect::<Vec<_>>())
    }

    fn send(inputs: &[INPUT]) -> Result<(), String> {
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        if sent as usize == inputs.len() {
            return Ok(());
        }
        Err("Windows a refusé l'action : l'écran est verrouillé, ou la fenêtre visée tourne en administrateur".into())
    }

    /// `ctrl+shift+s`, `enter`, `f5`…
    pub(super) fn keys(text: &str) -> Result<Vec<VIRTUAL_KEY>, String> {
        let parts = text
            .split('+')
            .map(str::trim)
            .filter(|part| !part.is_empty());
        let codes = parts.map(|part| {
            let name = part.to_lowercase();
            let function = name
                .strip_prefix('f')
                .and_then(|number| number.parse::<u16>().ok())
                .filter(|n| (1..=24).contains(n));
            Ok(match name.as_str() {
                "ctrl" | "control" => VK_CONTROL,
                "shift" | "maj" => VK_SHIFT,
                "alt" => VK_MENU,
                "win" | "windows" | "super" | "meta" => VK_LWIN,
                "enter" | "return" | "entrée" => VK_RETURN,
                "tab" => VK_TAB,
                "esc" | "escape" | "échap" => VK_ESCAPE,
                "space" | "espace" => VK_SPACE,
                "backspace" => VK_BACK,
                "delete" | "del" | "suppr" => VK_DELETE,
                "insert" => VK_INSERT,
                "home" => VK_HOME,
                "end" => VK_END,
                "pageup" | "page_up" => VK_PRIOR,
                "pagedown" | "page_down" => VK_NEXT,
                "up" | "arrowup" => VK_UP,
                "down" | "arrowdown" => VK_DOWN,
                "left" | "arrowleft" => VK_LEFT,
                "right" | "arrowright" => VK_RIGHT,
                _ if function.is_some() => VK_F1 + function.unwrap_or(1) - 1,
                // Where the letter is on this keyboard.
                _ if name.encode_utf16().count() == 1 => {
                    let found = unsafe { VkKeyScanW(name.encode_utf16().next().unwrap_or(0)) };
                    if found == -1 {
                        return Err(format!(
                            "la touche « {part} » n'est pas sur ce clavier : utilise l'action type"
                        ));
                    }
                    (found & 0xFF) as VIRTUAL_KEY
                }
                _ => return Err(format!("touche inconnue : {part}")),
            })
        });
        let codes = codes.collect::<Result<Vec<_>, String>>()?;
        if codes.is_empty() {
            Err("aucune touche".into())
        } else {
            Ok(codes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_of_the_picture_falls_at_the_same_place_on_the_screen() {
        assert_eq!(on_screen(640, 360, (2560, 1440)).unwrap(), (1281, 721));
        assert_eq!(on_screen(10, 20, (1024, 768)).unwrap(), (10, 20));
        assert_eq!(on_screen(1279, 719, (2560, 1440)).unwrap(), (2559, 1439));
        for (x, y) in [(-1, 5), (1280, 5), (5, 720)] {
            assert!(on_screen(x, y, (2560, 1440)).is_err(), "{x} {y}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn keys_are_read_by_name() {
        assert_eq!(windows::keys("ctrl+shift+F5").unwrap(), [0x11, 0x10, 0x74]);
        assert_eq!(windows::keys("Enter").unwrap(), [0x0D]);
        assert!(windows::keys("").is_err() && windows::keys("ctrl+truc").is_err());
    }
}
