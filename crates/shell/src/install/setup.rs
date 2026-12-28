//! A manual installation can provision optional readers. The updater never enters here.
use super::*;
use reader::Kind;
use smooth_core::config::Config;
use smooth_platform::pawnio;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{CheckDlgButton, IsDlgButtonChecked, BST_CHECKED};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;

const DIALOG: PCWSTR = PCWSTR(201 as _);
const AUTO: i32 = 11;
const CPU: i32 = 13;
const NET: i32 = 14;
const AUTO_BIT: isize = 1;
const CPU_BIT: isize = 2;
const NET_BIT: isize = 4;
const ACCEPTED: isize = 8;
const CHECKS: [(i32, isize); 3] = [(AUTO, AUTO_BIT), (CPU, CPU_BIT), (NET, NET_BIT)];

pub struct Choice {
    auto: bool,
    cpu: bool,
    net: bool,
}

unsafe extern "system" fn dialog(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                let text = |id, s: &str| {
                    let _ = SetDlgItemTextW(h, id, &HSTRING::from(s));
                };
                text(10, &format!("Smooth {}    ·    {}", env!("CARGO_PKG_VERSION"), tr("Settings")));
                text(AUTO, tr("Install updates automatically"));
                text(12, &format!("GitHub · damian5602/smooth · {}", tr("Smooth will restart")));
                text(CPU, "CPU · AMD Tctl (PawnIO)");
                text(NET, &format!("{} · {}", tr("Network"), tr("Live app speeds")));
                text(15, tr("Task Scheduler requires one-time administrator approval"));
                text(IDOK.0, tr("Continue"));
                text(IDCANCEL.0, tr("Cancel"));
                for (id, bit) in CHECKS {
                    if l.0 & bit != 0 {
                        let _ = CheckDlgButton(h, id, BST_CHECKED);
                    }
                    if l.0 & (bit << 3) != 0 {
                        if let Ok(control) = GetDlgItem(Some(h), id) {
                            let _ = EnableWindow(control, false);
                        }
                    }
                }
                1
            }
            WM_COMMAND if w.0 as u16 == IDOK.0 as u16 => {
                let mut value = ACCEPTED;
                for (id, bit) in CHECKS {
                    if IsDlgButtonChecked(h, id) != 0 {
                        value |= bit;
                    }
                }
                let _ = EndDialog(h, value);
                1
            }
            WM_COMMAND if w.0 as u16 == IDCANCEL.0 as u16 => {
                let _ = EndDialog(h, 0);
                1
            }
            WM_CLOSE => {
                let _ = EndDialog(h, 0);
                1
            }
            _ => 0,
        }
    }
}

pub fn choose() -> windows::core::Result<Option<Choice>> {
    let cfg = Config::load(&crate::app::file("config.toml"));
    smooth_core::i18n::set_language(smooth_core::i18n::resolve(&cfg.general.language, util::system_look().language));
    let cpu = cfg.bar.pawnio && pawnio::installed() && reader::ready(Kind::PawnIo);
    let net = cfg.bar.network_reader && reader::ready(Kind::Network);
    let mut flags = isize::from(cfg.general.auto_update && cfg.general.updates);
    if cpu {
        flags |= CPU_BIT;
    }
    if cpu || !pawnio::supported() {
        flags |= CPU_BIT << 3;
    }
    if net {
        flags |= NET_BIT | (NET_BIT << 3);
    }
    let result = unsafe { DialogBoxParamW(Some(GetModuleHandleW(None)?.into()), DIALOG, None, Some(dialog), LPARAM(flags)) };
    if result < 0 {
        return Err(Error::from_thread());
    }
    Ok((result & ACCEPTED != 0).then_some(Choice { auto: result & AUTO_BIT != 0, cpu: !cpu && result & CPU_BIT != 0, net: !net && result & NET_BIT != 0 }))
}

impl Choice {
    pub fn apply(self) -> Done {
        let path = crate::app::file("config.toml");
        if path.try_exists()? && smooth_core::store::read(&path).is_none() {
            return Err(wrong(tr("That did not work")));
        }
        // The previous copy may have saved more settings while closing.
        let mut cfg = Config::load(&path);
        let before = cfg.clone();
        let mut cpu = self.cpu;
        if cpu && !pawnio::installed() {
            let ask = HSTRING::from(tr("Download and run the official PawnIO driver installer?"));
            cpu = unsafe { MessageBoxW(None, &ask, w!("Smooth · PawnIO"), MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION | MB_SETFOREGROUND) } == IDYES;
            if cpu && !pawnio::install() {
                failed(&wrong(format!("PawnIO · {}", tr("That did not work"))));
                cpu = false;
            }
        }
        let result = reader::prepare(cpu, self.net);
        cfg.bar.pawnio |= cpu && reader::ready(Kind::PawnIo);
        cfg.bar.network_reader |= self.net && reader::ready(Kind::Network);
        cfg.general.auto_update = self.auto;
        cfg.general.updates |= self.auto;
        if cfg != before {
            cfg.save(&path).map_err(wrong)?;
        }
        result
    }
}

#[test]
fn setup_dialog_reflects_existing_readers_without_installing() -> Done {
    unsafe {
        let h = CreateDialogParamW(Some(GetModuleHandleW(None)?.into()), DIALOG, None, Some(dialog), LPARAM(1 | 18))?;
        assert_eq!(IsDlgButtonChecked(h, AUTO), 1);
        assert_eq!(IsDlgButtonChecked(h, CPU), 1);
        assert_eq!(IsDlgButtonChecked(h, NET), 0);
        assert!(!windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(GetDlgItem(Some(h), CPU)?).as_bool());
        DestroyWindow(h)
    }
}
