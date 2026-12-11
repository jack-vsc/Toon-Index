//! A janela do navegador do app fica fora da tela e também fora da barra de tarefas e do Alt+Tab:
//! tudo acontece por baixo dos panos. Ela só volta a ser uma janela comum quando a pessoa pede para
//! resolver uma verificação ou um login no PC.
//!
//! As janelas do app são as do Chromium/Edge paradas em -32000 sem estar minimizadas (minimizadas
//! também ficam lá, mas essas são da pessoa e não são tocadas).

/// Tira da barra de tarefas as janelas do navegador do app que estão fora da tela.
pub fn hide_offscreen() {
    #[cfg(windows)]
    imp::each_browser_window(|w, left| {
        if left <= -30_000 {
            imp::set_tool_window(w, true);
        }
    });
}

/// A janela que acabou de ir para a tela (em `left`) volta para a barra de tarefas.
pub fn show_at(left: i64) {
    #[cfg(windows)]
    imp::each_browser_window(|w, l| {
        if (l - left).abs() < 40 {
            imp::set_tool_window(w, false);
        }
    });
    #[cfg(not(windows))]
    let _ = left;
}

/// Um clique de mouse de verdade no ponto `(x, y)` da tela (em pixels), na janela do navegador do
/// app que está ali: ela fica por cima de tudo durante o clique, e o cursor volta para onde
/// estava. `action` é "tap", "down" ou "up". É o toque da pessoa no celular chegando ao PC como se
/// ela estivesse no mouse, igual a um acesso remoto.
pub fn real_click(x: i32, y: i32, near_left: i32, action: &str) -> anyhow::Result<()> {
    #[cfg(windows)]
    return imp::real_click(x, y, near_left, action);
    #[cfg(not(windows))]
    {
        let _ = (x, y, near_left, action);
        anyhow::bail!("clique de verdade só no Windows")
    }
}

/// De tempos em tempos, para as janelas novas que o navegador abre.
pub fn keep_hidden() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        tokio::spawn(async {
            loop {
                hide_offscreen();
                tokio::time::sleep(std::time::Duration::from_millis(700)).await;
            }
        });
    });
}

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GetClassNameW, GetWindowLongPtrW, GetWindowRect, IsIconic,
        IsWindowVisible, SW_HIDE, SW_SHOWNA, SetWindowLongPtrW, ShowWindow, WS_EX_APPWINDOW,
        WS_EX_TOOLWINDOW,
    };
    use windows::core::BOOL;

    pub fn each_browser_window(mut f: impl FnMut(HWND, i64)) {
        let mut found: Vec<(isize, i64)> = Vec::new();
        unsafe extern "system" fn visit(w: HWND, data: LPARAM) -> BOOL {
            let found = unsafe { &mut *(data.0 as *mut Vec<(isize, i64)>) };
            unsafe {
                if !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() {
                    return true.into();
                }
                let mut class = [0u16; 64];
                let n = GetClassNameW(w, &mut class) as usize;
                if String::from_utf16_lossy(&class[..n]) != "Chrome_WidgetWin_1" {
                    return true.into();
                }
                let mut r = RECT::default();
                if GetWindowRect(w, &mut r).is_ok() {
                    found.push((w.0 as isize, r.left as i64));
                }
            }
            true.into()
        }
        unsafe {
            let _ = EnumWindows(Some(visit), LPARAM(&mut found as *mut _ as isize));
        }
        for (w, left) in found {
            f(HWND(w as *mut _), left);
        }
    }

    pub fn real_click(x: i32, y: i32, near_left: i32, action: &str) -> anyhow::Result<()> {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN,
            MOUSEEVENTF_LEFTUP, MOUSEINPUT, SendInput,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetCursorPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE, SetCursorPos,
            SetForegroundWindow, SetWindowPos,
        };
        // A janela do app que tem o ponto: a mais perto de onde ela foi posta, porque o Edge ou o
        // Chrome da pessoa podem estar no mesmo lugar.
        let mut best: Option<(HWND, i64)> = None;
        each_browser_window(|w, left| {
            let mut r = RECT::default();
            if unsafe { GetWindowRect(w, &mut r) }.is_err()
                || x < r.left
                || x >= r.right
                || y < r.top
                || y >= r.bottom
            {
                return;
            }
            let distance = (left - near_left as i64).abs();
            if best.is_none_or(|(_, d)| distance < d) {
                best = Some((w, distance));
            }
        });
        let (window, _) =
            best.ok_or_else(|| anyhow::anyhow!("a janela da verificação não está na tela"))?;
        let send = |flags: MOUSE_EVENT_FLAGS| {
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dwFlags: flags,
                        ..Default::default()
                    },
                },
            };
            unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
        };
        unsafe {
            let mut before = POINT::default();
            let _ = GetCursorPos(&mut before);
            let _ = SetWindowPos(
                window,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE,
            );
            let _ = SetForegroundWindow(window);
            let _ = SetCursorPos(x, y);
            std::thread::sleep(std::time::Duration::from_millis(60));
            if matches!(action, "tap" | "down") {
                send(MOUSEEVENTF_LEFTDOWN);
            }
            if action == "tap" {
                std::thread::sleep(std::time::Duration::from_millis(90));
            }
            if matches!(action, "tap" | "up") {
                send(MOUSEEVENTF_LEFTUP);
                std::thread::sleep(std::time::Duration::from_millis(60));
                let _ = SetWindowPos(
                    window,
                    Some(HWND_NOTOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE,
                );
                let _ = SetCursorPos(before.x, before.y);
            }
        }
        Ok(())
    }

    pub fn set_tool_window(w: HWND, tool: bool) {
        unsafe {
            let style = GetWindowLongPtrW(w, GWL_EXSTYLE);
            let wanted = if tool {
                (style | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize)
            } else {
                style & !(WS_EX_TOOLWINDOW.0 as isize)
            };
            if wanted == style {
                return;
            }
            // A barra de tarefas só relê o estilo de uma janela que some e volta.
            let _ = ShowWindow(w, SW_HIDE);
            SetWindowLongPtrW(w, GWL_EXSTYLE, wanted);
            let _ = ShowWindow(w, SW_SHOWNA);
        }
    }
}
