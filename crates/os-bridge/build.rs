fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "macos" {
        return;
    }

    use std::env;
    use std::path::PathBuf;
    use std::process::Command;

    println!("cargo:rerun-if-changed=src/macos/IOBluetoothBridge.swift");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let obj_path = out_dir.join("IOBluetoothBridge.o");
    let lib_path = out_dir.join("libIOBluetoothBridge.a");

    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_else(|_| "aarch64".to_string());
    let swift_arch = match target_arch.as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        other => other,
    };
    let swift_target = format!("{swift_arch}-apple-macosx13.0");

    let sdk_path = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());

    let mut swiftc = Command::new("swiftc");
    swiftc.args([
        "-swift-version",
        "5",
        "-target",
        &swift_target,
        "-parse-as-library",
        "-O",
        "-c",
        "src/macos/IOBluetoothBridge.swift",
        "-o",
    ]);
    swiftc.arg(&obj_path);
    if let Some(ref sdk) = sdk_path {
        swiftc.args(["-sdk", sdk]);
    }

    let status = swiftc.status().expect("failed to invoke swiftc on macOS");
    assert!(
        status.success(),
        "swiftc compilation of IOBluetoothBridge.swift failed for target {swift_target}"
    );

    let ar_status = Command::new("ar")
        .args(["rcs"])
        .arg(&lib_path)
        .arg(&obj_path)
        .status()
        .expect("failed to invoke ar on macOS");
    assert!(
        ar_status.success(),
        "ar archiving of libIOBluetoothBridge.a failed"
    );

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-search=native=/usr/lib/swift");

    if let Ok(out) = Command::new("xcrun")
        .args(["--find", "swiftc"])
        .output()
    {
        if out.status.success() {
            let swiftc_path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
            if let Some(lib_dir) = swiftc_path
                .parent()
                .and_then(|p| p.parent())
                .map(|p| p.join("lib/swift/macosx"))
            {
                if lib_dir.exists() {
                    println!("cargo:rustc-link-search=native={}", lib_dir.display());
                }
            }
        }
    }

    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    println!("cargo:rustc-link-lib=static=IOBluetoothBridge");
    println!("cargo:rustc-link-lib=framework=IOBluetooth");
    println!("cargo:rustc-link-lib=framework=CoreBluetooth");
    println!("cargo:rustc-link-lib=framework=CoreAudio");
    println!("cargo:rustc-link-lib=framework=AudioToolbox");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=Foundation");
}
