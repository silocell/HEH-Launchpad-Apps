// The Windows EXE gets the launcher's icon and its name in Properties.
fn main() {
    println!("cargo:rerun-if-changed=../../launcher/icons/launcher.ico");
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("../../launcher/icons/launcher.ico");
        r.set("ProductName", "HWL Launcher");
        r.set("FileDescription", "HWL Launcher");
        r.set("CompanyName", "HWL Systems");
        r.set("LegalCopyright", "Copyright (c) 2026 silocell");
        r.compile().expect("Windows resources");
    }
}
