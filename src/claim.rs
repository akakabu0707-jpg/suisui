//! 「フォルダーを開く」と Windowsキー+E を、すいすいで受け取る。
//!
//! 変えるのは自分のユーザー用の設定（HKEY_CURRENT_USER\Software\Classes）だけ。管理者の権限はいらない。
//! 変える前の値を控えておき、やめるときは元どおりにする。ほかのアプリがあとから変えた値には触らない。
//! すいすいが起動できなかったり落ちたりしたときは、フォルダーを開けなくならないように、自動でやめる。

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    /// Windowsキー+E
    Keys,
    /// ほかのアプリが開くフォルダーとドライブ
    Folders,
}

#[cfg(windows)]
mod os {
    use super::*;
    use windows::core::*;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::*;
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

    const ROOT: &str = "Software\\Classes\\";
    const BEFORE: &str = "Software\\Suisui\\Before";

    fn exe() -> String {
        std::env::current_exe().unwrap_or_default().display().to_string()
    }
    /// (場所, 名前（空なら既定の値）, 中身)
    fn values(w: What) -> Vec<(String, &'static str, String)> {
        let mut v = vec![];
        match w {
            What::Keys => {
                let k = format!("{ROOT}CLSID\\{{52205fd8-5dfb-447d-801a-d0b52f2e83e1}}\\shell\\opennewwindow\\command");
                v.push((k.clone(), "", format!("\"{}\"", exe())));
                v.push((k, "DelegateExecute", String::new()));
            }
            What::Folders => {
                for c in ["Directory", "Drive"] {
                    let k = format!("{ROOT}{c}\\shell\\open\\command");
                    // 「C:\」の最後の \ が閉じの " を打ち消してしまわないように、\. を付ける
                    v.push((k.clone(), "", format!("\"{}\" \"%1\\.\"", exe())));
                    v.push((k, "DelegateExecute", String::new()));
                    v.push((format!("{ROOT}{c}\\shell"), "", "open".into()));
                }
            }
        }
        v
    }
    pub(super) fn get(key: &str, name: &str) -> Option<String> {
        let mut b = [0u16; 2048];
        let mut n = size_of_val(&b) as u32;
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND, None, Some(b.as_mut_ptr() as _), Some(&mut n)) };
        (r == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
    }
    pub(super) fn put(key: &str, name: &str, data: &str) -> bool {
        let d: Vec<u16> = data.encode_utf16().chain([0]).collect();
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_SZ.0, Some(d.as_ptr() as _), d.len() as u32 * 2) == ERROR_SUCCESS }
    }
    fn cut(key: &str, name: &str) {
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name));
        }
    }
    #[cfg(test)]
    pub(super) fn exists(key: &str) -> bool {
        counts(key).is_some()
    }
    /// 中にあるキーと値の数
    fn counts(key: &str) -> Option<(u32, u32)> {
        unsafe {
            let mut h = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(key), None, KEY_READ, &mut h) != ERROR_SUCCESS {
                return None;
            }
            let (mut keys, mut vals) = (0, 0);
            let r = RegQueryInfoKeyW(h, None, None, None, Some(&mut keys), None, None, Some(&mut vals), None, None, None, None);
            let _ = RegCloseKey(h);
            (r == ERROR_SUCCESS).then_some((keys, vals))
        }
    }
    /// 空になったキーを、下から順に片付ける。何か残っていれば消さない
    fn prune(key: &str) {
        let mut k = key.to_string();
        while k.len() > ROOT.len() && !k.ends_with("\\CLSID") {
            if counts(&k) != Some((0, 0)) || unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(&k)) } != ERROR_SUCCESS {
                return;
            }
            k.truncate(k.rfind('\\').unwrap_or(0));
        }
    }
    fn told() {
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
    fn ours(s: &str) -> bool {
        s.to_lowercase().contains("\\suisui")
    }

    /// いま、すいすいが受け取っているか
    pub fn on(w: What) -> bool {
        let v = values(w);
        get(&v[0].0, "").is_some_and(|s| ours(&s))
    }
    pub fn set(w: What, on: bool) -> bool {
        let mine = self::on(w);
        let mut ok = true;
        for (key, name, data) in values(w) {
            let slot = format!("{key}|{name}");
            if on {
                if !mine {
                    // 前の値を控える。なかったことも覚えておく
                    let old = get(&key, name).map_or("なし".to_string(), |s| format!("あり{s}"));
                    ok &= put(BEFORE, &slot, &old);
                }
                ok = ok && put(&key, name, &data);
            } else if mine {
                match get(BEFORE, &slot).as_deref().and_then(|s| s.strip_prefix("あり")) {
                    Some(old) => ok &= put(&key, name, old),
                    None => cut(&key, name),
                }
                cut(BEFORE, &slot);
            }
        }
        if !on {
            values(w).iter().for_each(|v| prune(&v.0));
        } else if !ok {
            // 途中までの状態を残さない
            set(w, false);
        }
        told();
        ok
    }
}

#[cfg(not(windows))]
mod os {
    use super::*;
    use std::sync::Mutex;
    static ON: Mutex<Vec<What>> = Mutex::new(vec![]);
    pub fn on(w: What) -> bool {
        ON.lock().unwrap().contains(&w)
    }
    pub fn set(w: What, on: bool) -> bool {
        let mut v = ON.lock().unwrap();
        v.retain(|x| *x != w);
        if on {
            v.push(w);
        }
        true
    }
}
pub use os::*;

/// 全部やめて、エクスプローラーに返す。返したものがあれば true
pub fn give_back() -> bool {
    [What::Keys, What::Folders].into_iter().filter(|w| on(*w) && set(*w, false)).count() > 0
}
/// 置き場所が変わっていたら、新しい場所に直す
pub fn renew() {
    for w in [What::Keys, What::Folders] {
        if on(w) {
            set(w, true);
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    const D: &str = "Software\\Classes\\Directory\\shell";
    const E: &str = "Software\\Classes\\CLSID\\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
    #[test]
    fn leaves_no_trace() {
        let had = exists(D);
        for w in [What::Keys, What::Folders] {
            assert!(!on(w));
            assert!(set(w, true) && on(w));
            // 2回押しても、控えが上書きされない
            assert!(set(w, true) && on(w));
        }
        assert_eq!(get(D, "").as_deref(), Some("open"));
        assert!(give_back());
        assert!(!on(What::Keys) && !on(What::Folders));
        assert!(!exists(E));
        assert_eq!(exists(D), had);
        assert!(!give_back());
    }
    #[test]
    fn keeps_what_was_there() {
        let c = format!("{D}\\open\\command");
        put(D, "", "other");
        put(&c, "", "\"C:\\Other\\files.exe\" \"%1\"");
        set(What::Folders, true);
        assert!(get(&c, "").unwrap().contains("suisui"));
        set(What::Folders, false);
        assert_eq!((get(D, "").as_deref(), get(&c, "").as_deref()), (Some("other"), Some("\"C:\\Other\\files.exe\" \"%1\"")));
        // すいすいのものでなければ、やめても触らない
        set(What::Folders, false);
        assert_eq!(get(D, "").as_deref(), Some("other"));
        unsafe {
            let _ = windows::Win32::System::Registry::RegDeleteTreeW(windows::Win32::System::Registry::HKEY_CURRENT_USER, &windows::core::HSTRING::from(D));
        }
    }
}
