use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo::rerun-if-changed=../../version.json");
    println!("cargo::rerun-if-changed=notdiscord.rc");
    let target = env::var("TARGET").expect("Cargo target");
    if !target.ends_with("-windows-msvc") {
        return;
    }

    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../version.json")).expect("valid version.json");
    let version = manifest["version"].as_str().expect("application version");
    assert!(
        version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-+".contains(&byte)),
        "invalid application version"
    );
    let numbers = version
        .split(['-', '+'])
        .next()
        .unwrap()
        .split('.')
        .map(|part| part.parse::<u16>().expect("Windows version component"))
        .collect::<Vec<_>>();
    let [major, minor, patch] = numbers.as_slice() else {
        panic!("expected major.minor.patch in version.json");
    };

    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    fs::write(
        output.join("notdiscord_version.h"),
        format!(
            "#define ND_VERSION {major},{minor},{patch},0\n#define ND_VERSION_TEXT \"{version}\"\n"
        ),
    )
    .expect("write application version header");
    let resource = output.join("notdiscord.res");
    let status = find_msvc_tools::find(&target, "rc.exe")
        .expect("Windows SDK resource compiler (rc.exe) is required")
        .args(["/nologo", "/i"])
        .arg(&output)
        .arg("/fo")
        .arg(&resource)
        .arg("notdiscord.rc")
        .status()
        .expect("run Windows resource compiler");
    assert!(
        status.success(),
        "Windows resource compiler failed: {status}"
    );
    println!(
        "cargo::rustc-link-arg-bin=NotDiscord={}",
        resource.display()
    );
}
