use std::{env, fs, path::PathBuf, process::Command};

fn resource_compiler() -> PathBuf {
    if let Some(rc) = env::var_os("RC") { return rc.into(); }
    if Command::new("rc.exe").arg("/?").output().is_ok() { return "rc.exe".into(); }
    for var in ["WindowsSdkVerBinPath", "WindowsSdkDir"] {
        if let Some(dir) = env::var_os(var) {
            let dir = PathBuf::from(dir);
            for rc in [dir.join("x64/rc.exe"), dir.join("bin/x64/rc.exe")] {
                if rc.is_file() { return rc; }
            }
        }
    }
    if let Some(pf) = env::var_os("ProgramFiles(x86)") {
        let bin = PathBuf::from(pf).join("Windows Kits/10/bin");
        let mut versions: Vec<_> = fs::read_dir(bin).into_iter().flatten()
            .flatten().map(|entry| entry.path()).collect();
        versions.sort();
        for version in versions.into_iter().rev() {
            let rc = version.join("x64/rc.exe");
            if rc.is_file() { return rc; }
        }
    }
    panic!("Windows SDK rc.exe not found. Install the Windows SDK with Visual Studio C++ Build Tools, or set RC to its full path.");
}

fn rc_path(path: PathBuf) -> String {
    path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"")
}

fn main() {
    for file in ["assets/branding/app.ico", "assets/windows/app.manifest", "Cargo.toml"] {
        println!("cargo:rerun-if-changed={file}");
    }
    for var in ["RC", "WindowsSdkDir", "WindowsSdkVerBinPath", "ProgramFiles(x86)"] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return; }
    assert_eq!(env::var("CARGO_CFG_TARGET_ENV").as_deref(), Ok("msvc"),
        "The supported Windows release target is x86_64-pc-windows-msvc.");
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let major = env::var("CARGO_PKG_VERSION_MAJOR").unwrap();
    let minor = env::var("CARGO_PKG_VERSION_MINOR").unwrap();
    let patch = env::var("CARGO_PKG_VERSION_PATCH").unwrap();
    let suffix = env::var("CARGO_PKG_VERSION_PRE").unwrap_or_default();
    let version = format!("{major}.{minor}.{patch}{suffix}");
    let numeric = format!("{major},{minor},{patch},0");
    let script = format!(r#"#pragma code_page(65001)
1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Gordon-li-PCC\0"
      VALUE "FileDescription", "XStreamPad - Xbox Streaming & Mapping Control Pad\0"
      VALUE "FileVersion", "{version}\0"
      VALUE "InternalName", "XStreamPad\0"
      VALUE "OriginalFilename", "XStreamPad.exe\0"
      VALUE "ProductName", "XStreamPad / X流柄\0"
      VALUE "ProductVersion", "{version}\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#, icon = rc_path(root.join("assets/branding/app.ico")),
        manifest = rc_path(root.join("assets/windows/app.manifest")));
    let rc_file = out.join("xstreampad.rc");
    let res = out.join("xstreampad.res");
    fs::write(&rc_file, script).expect("write resource script");
    let result = Command::new(resource_compiler()).arg("/nologo")
        .arg("/fo").arg(&res).arg(&rc_file).output().expect("run rc.exe");
    assert!(result.status.success(), "rc.exe failed:\n{}\n{}",
        String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
    println!("cargo:rustc-link-arg-bin=xstreampad={}", res.display());
    // The complete manifest is embedded as resource 1 above, including asInvoker.
    println!("cargo:rustc-link-arg-bin=xstreampad=/MANIFEST:NO");
}
