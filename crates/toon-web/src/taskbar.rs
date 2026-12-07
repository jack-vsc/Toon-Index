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
