//! macOS privacy gates. No permission is requested until the corresponding feature is used.

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)] // objc 0.2 macros check their legacy cargo-clippy feature in the caller.
pub fn microphone() -> anyhow::Result<()> {
    use objc::{class, msg_send, sel, sel_impl};
    use objc::runtime::{Object, BOOL, YES};
    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" { static AVMediaTypeAudio: *mut Object; }
    // SAFETY: AVFoundation provides the class and constant; the copied completion block
    // owns its channel sender until AVFoundation releases it.
    unsafe {
        let status: isize = msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio];
        if status == 3 { return Ok(()) }
        if status != 0 { anyhow::bail!("microphone_permission") }
        let (send, receive) = std::sync::mpsc::channel();
        let completion = block::ConcreteBlock::new(move |granted: BOOL| { let _ = send.send(granted == YES); }).copy();
        let _: () = msg_send![class!(AVCaptureDevice), requestAccessForMediaType: AVMediaTypeAudio completionHandler: &*completion];
        if !receive.recv()? { anyhow::bail!("microphone_permission") }
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn microphone() -> anyhow::Result<()> { Ok(()) }

#[cfg(target_os = "macos")]
pub fn accessibility() -> bool {
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" { fn AXIsProcessTrusted() -> bool; }
    // SAFETY: the system function takes no arguments and returns the current trust state.
    unsafe { AXIsProcessTrusted() }
}

#[cfg(not(target_os = "macos"))]
pub fn accessibility() -> bool { true }

#[cfg(target_os = "macos")]
pub fn request_accessibility() -> bool {
    use core_foundation::{base::TCFType, boolean::CFBoolean, dictionary::CFDictionary, string::CFString};
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrustedWithOptions(options: core_foundation::dictionary::CFDictionaryRef) -> bool;
    }
    let options = CFDictionary::from_CFType_pairs(&[
        (CFString::new("AXTrustedCheckOptionPrompt").as_CFType(), CFBoolean::true_value().as_CFType()),
    ]);
    // SAFETY: options is a live CFDictionary containing the documented prompt option.
    unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) }
}

#[cfg(not(target_os = "macos"))]
pub fn request_accessibility() -> bool { true }

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Permissions { pub macos: bool, pub microphone: String, pub accessibility: bool }

pub fn permissions() -> Permissions {
    #[cfg(target_os = "macos")]
    let microphone = {
        use objc::{class, msg_send, sel, sel_impl};
        use objc::runtime::Object;
        #[link(name = "AVFoundation", kind = "framework")]
        extern "C" { static AVMediaTypeAudio: *mut Object; }
        #[allow(unexpected_cfgs)]
        let status: isize = unsafe { msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio] };
        match status { 0 => "notDetermined", 3 => "granted", _ => "denied" }.into()
    };
    #[cfg(not(target_os = "macos"))]
    let microphone = "granted".into();
    Permissions { macos: cfg!(target_os = "macos"), microphone, accessibility: accessibility() }
}

pub fn open_privacy(app: &tauri::AppHandle, kind: &str) -> Result<(), String> {
    if !cfg!(target_os = "macos") { return Ok(()) }
    let pane = match kind {
        "microphone" => "Privacy_Microphone",
        "accessibility" => "Privacy_Accessibility",
        _ => return Err("invalid_request".into()),
    };
    tauri_plugin_opener::OpenerExt::opener(app)
        .open_url(format!("x-apple.systempreferences:com.apple.preference.security?{pane}"), None::<&str>).map_err(crate::text)
}
