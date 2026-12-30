fn main() {
    println!("cargo:rerun-if-changed=ui/main.slint");
    println!("cargo:rerun-if-changed=assets/fonts/NotoSansCJKsc-Regular.otf");
    slint_build::compile("ui/main.slint").expect("failed to compile ui/main.slint");
}