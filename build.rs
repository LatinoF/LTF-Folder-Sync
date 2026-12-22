//! Embeds the app icon, the frames of the turning tray icon, and the names
//! Windows shows for the program.

/// Resource id of the first frame; `tray.rs` uses the same.
const FIRST_FRAME: u32 = 101;
const FRAMES: u32 = 8;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/tray");
    println!("cargo:rerun-if-changed=build.rs");
    let folder = env!("CARGO_MANIFEST_DIR").replace('\\', "/");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon_with_id(&format!("{folder}/assets/app.ico"), "1");
    for frame in 0..FRAMES {
        resource.set_icon_with_id(
            &format!("{folder}/assets/tray/sync{frame}.ico"),
            &(FIRST_FRAME + frame).to_string(),
        );
    }
    resource
        .set("ProductName", "LTF Folder Sync")
        .set("FileDescription", "LTF Folder Sync")
        .compile()
        .expect("embed the application icon");
}
