// Stitches embed/ui_*.txt into OUT_DIR/ui_gen.rs at build time.
fn main() {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let dest = out.join("ui_gen.rs");
    let mut body = String::new();
    for name in ["ui_0.txt", "ui_1.txt", "ui_2.txt"] {
        let p = std::path::Path::new("embed").join(name);
        body.push_str(&std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display())));
    }
    std::fs::write(&dest, body).unwrap();
    println!("cargo:rerun-if-changed=embed/ui_0.txt");
    println!("cargo:rerun-if-changed=embed/ui_1.txt");
    println!("cargo:rerun-if-changed=embed/ui_2.txt");
}
