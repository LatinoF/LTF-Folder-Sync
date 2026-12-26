//! Embeds the app icon, the frames of the turning tray icon, and the names
//! Windows shows for the program.

/// Resource ids of the first frame for a dark and a light taskbar; `tray.rs`
/// uses the same.
const DARK: u32 = 101;
const LIGHT: u32 = 111;
const FRAMES: u32 = 8;

/// The app's registration with Google, as its console gives it for download.
/// Google does not allow it in a public repository: without the file, the app
/// is built without Google Drive.
fn google() {
    println!("cargo:rerun-if-changed=google-client.json");
    let Ok(text) = std::fs::read_to_string("google-client.json") else {
        return;
    };
    let value = |name: &str| {
        let rest = text.split_once(&format!("\"{name}\""))?.1;
        rest.split('"').nth(1)
    };
    let (Some(id), Some(secret)) = (value("client_id"), value("client_secret")) else {
        panic!("google-client.json is not the file of a desktop app");
    };
    println!("cargo:rustc-env=GOOGLE_CLIENT_ID={id}");
    println!("cargo:rustc-env=GOOGLE_CLIENT_SECRET={secret}");
}

/// The library that Explorer loads for the badges. It has no dependencies, so
/// the compiler alone makes it, and the app brings it along.
fn badges() {
    println!("cargo:rerun-if-changed=src/badges/dll.rs");
    println!("cargo:rerun-if-changed=src/badges/status.rs");
    println!("cargo:rerun-if-changed=assets/badges");
    let variable = |name: &str| std::env::var(name).expect("cargo sets it");
    let mut compiler = std::process::Command::new(variable("RUSTC"));
    compiler
        .args(["--edition", "2024", "--crate-type", "cdylib"])
        .args(["--crate-name", "ltf_badges", "--cap-lints", "allow"])
        .args(["-C", "opt-level=s", "-C", "strip=symbols", "-C", "lto=fat"])
        // Explorer must not need anything else.
        .args(["-C", "target-feature=+crt-static"])
        .args(["--target", &variable("TARGET"), "-o"])
        .arg(format!("{}/ltf-badges.dll", variable("OUT_DIR")))
        .arg("src/badges/dll.rs");
    // Lets tests use another name for the shared memory.
    if std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_some() {
        compiler.args(["-C", "debug-assertions=on"]);
    }
    let done = compiler.status().expect("start the compiler");
    assert!(done.success(), "the library for Explorer was not built");
}

fn main() {
    google();
    badges();
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/tray");
    println!("cargo:rerun-if-changed=build.rs");
    let folder = env!("CARGO_MANIFEST_DIR").replace('\\', "/");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon_with_id(&format!("{folder}/assets/app.ico"), "1");
    for (theme, first) in [("dark", DARK), ("light", LIGHT)] {
        for frame in 0..FRAMES {
            resource.set_icon_with_id(
                &format!("{folder}/assets/tray/{theme}{frame}.ico"),
                &(first + frame).to_string(),
            );
        }
    }
    resource
        .set("ProductName", "LTF Folder Sync")
        .set("FileDescription", "LTF Folder Sync")
        .compile()
        .expect("embed the application icon");
}
