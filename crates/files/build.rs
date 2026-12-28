//! Gives the program its icon, its manifest and what Explorer says about it.
fn main() {
    println!("cargo:rerun-if-changed=../shell/res");
    println!("cargo:rerun-if-changed=res");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("res/files.ico")
        .set_manifest_file("../shell/res/smooth.manifest")
        .set("ProductName", "Smooth")
        .set("FileDescription", "Smooth Files")
        .set("CompanyName", "Smooth contributors")
        .set("OriginalFilename", "smooth-files.exe")
        .set("InternalName", "smooth-files")
        .set("LegalCopyright", "Smooth contributors, GPL-3.0");
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
