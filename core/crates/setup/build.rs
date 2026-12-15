//! The icon of the tutor (a microphone with an amber arc) inside the exe, so Explorer, Start and the taskbar show it.
fn main() {
    println!("cargo:rerun-if-changed=../../../assets/icon/tutor-224350.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../../assets/icon/tutor-224350.ico");
        res.compile().expect("the icon was not embedded");
    }
}
