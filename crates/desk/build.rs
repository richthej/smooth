//! Gives the program its icon, its manifest and what Explorer says about it.
fn main() {
    println!("cargo:rerun-if-changed=../shell/res");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("../shell/res/smooth.ico")
        .set_manifest_file("../shell/res/smooth.manifest")
        .set("ProductName", "Smooth")
        .set("FileDescription", "Smooth Desktop")
        .set("CompanyName", "Smooth contributors")
        .set("OriginalFilename", "smooth-desktop.exe")
        .set("InternalName", "smooth-desktop")
        .set("LegalCopyright", "Smooth contributors, GPL-3.0");
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
