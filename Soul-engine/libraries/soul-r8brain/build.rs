fn main() {
    let root = "../../r8brain-free-src-master";
    println!("cargo:rerun-if-changed=bridge.cpp");
    println!("cargo:rerun-if-changed={root}");
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .include(root)
        .file("bridge.cpp")
        .warnings(false)
        .compile("soul_r8brain");
}
