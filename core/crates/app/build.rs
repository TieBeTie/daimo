//! The icon of the tutor (a microphone with an amber arc) inside the exe, so Explorer, Start and the taskbar show it.
fn main() {
    println!("cargo:rerun-if-changed=../../../assets/icon/tutor-224350.ico");
    let config = "../../../voice/config.json";
    println!("cargo:rerun-if-changed={config}");
    // the standard config as it is, the receiver of the journals and its code included (author, 2026-11-28)
    let defaults: serde_json::Value = serde_json::from_slice(&std::fs::read(config).unwrap()).unwrap();
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("default-config.json"), defaults.to_string()).unwrap();
    // Zoey on the card (feature cuda): ptts's CUDA backend links cuBLAS, cuBLASLt and cuRAND (cudarc's features in
    // xn), which a machine without the CUDA Toolkit does not have. Linked late, they load at the first call, so the
    // program starts without them; main.rs checks they load before Zoey goes to the card.
    let mut late = Vec::new();
    if std::env::var_os("CARGO_FEATURE_CUDA").is_some() {
        println!("cargo:rerun-if-env-changed=CUDA_PATH");
        let bin = std::path::PathBuf::from(std::env::var("CUDA_PATH").expect("the feature cuda needs CUDA_PATH")).join("bin").join("x64");
        for entry in std::fs::read_dir(&bin).expect("CUDA_PATH/bin/x64") {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            if name.ends_with(".dll") && ["cublas64_", "cublasLt64_", "curand64_"].iter().any(|p| name.starts_with(p)) {
                late.push(name);
            }
        }
        for name in &late {
            println!("cargo:rustc-link-arg-bin=tutor-core=/DELAYLOAD:{name}");
        }
        println!("cargo:rustc-link-arg-bin=tutor-core=delayimp.lib");
    }
    println!("cargo:rustc-env=CUDA_LATE_LIBRARIES={}", late.join(";"));
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../../assets/icon/tutor-224350.ico");
        res.compile().expect("the icon was not embedded");
    }
}
