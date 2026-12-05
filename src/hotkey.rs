//! 전역 단축키(키 하나, 조합키 없음). 브라우저가 전체 화면이어도 동작한다.
//! 유튜브 단축키(Space·K·J·L·M·F·C·숫자·방향키)와 브라우저 F5·F11·F12는 피했다.
//! 프로그램이 종료되면 Windows가 등록을 자동 해제하므로 아무것도 남지 않는다.
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action { Toggle, EchoDown, EchoUp, RevDown, RevUp, VolDown, VolUp }

pub const KEYS: [(Action, VIRTUAL_KEY, &str); 7] = [
    (Action::Toggle, VK_F2, "F2"),
    (Action::EchoDown, VK_F3, "F3"),
    (Action::EchoUp, VK_F4, "F4"),
    (Action::RevDown, VK_F6, "F6"),
    (Action::RevUp, VK_F7, "F7"),
    (Action::VolDown, VK_F8, "F8"),
    (Action::VolUp, VK_F9, "F9"),
];

pub fn key_name(a: Action) -> &'static str { KEYS.iter().find(|k| k.0 == a).map_or("", |k| k.2) }

/// 전용 스레드에서 등록하고 메시지를 기다린다. 등록 실패한 키 이름은 failed로 알려준다.
pub fn start(on_key: impl Fn(Action) + Send + 'static, failed: impl FnOnce(Vec<&'static str>) + Send + 'static) {
    std::thread::Builder::new().name("hotkey".into()).spawn(move || unsafe {
        let mut bad = vec![];
        for (i, (_, vk, name)) in KEYS.iter().enumerate() {
            // MOD_NOREPEAT: 키를 누르고 있어도 한 번만
            if RegisterHotKey(None, i as i32, MOD_NOREPEAT, vk.0 as u32).is_err() { bad.push(*name); }
        }
        failed(bad);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY {
                if let Some((a, _, _)) = KEYS.get(msg.wParam.0) { on_key(*a); }
            }
        }
    }).expect("hotkey thread");
}
