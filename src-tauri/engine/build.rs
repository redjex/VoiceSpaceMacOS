fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Static ONNX Runtime references Clang's platform availability helper.
        // Link it for the desktop app AND standalone engine examples/tests.
        let output = std::process::Command::new("xcrun").args(["clang", "--print-resource-dir"])
            .output().expect("Xcode Command Line Tools are required");
        assert!(output.status.success(), "Cannot locate Clang runtime");
        let root = String::from_utf8(output.stdout).expect("Invalid Clang resource path");
        println!("cargo:rustc-link-search=native={}/lib/darwin", root.trim());
        println!("cargo:rustc-link-lib=static=clang_rt.osx");
    }
}
