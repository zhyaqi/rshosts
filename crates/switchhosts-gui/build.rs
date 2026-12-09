fn main() {
    println!("cargo:rerun-if-changed=../../assets/taskbar.ico");

    #[cfg(target_os = "windows")]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../assets/taskbar.ico");
        resource.set("ProductName", "RsHosts");
        resource.set("FileDescription", "RsHosts");
        resource.set("LegalCopyright", "Copyright 2026 RsHosts contributors");
        resource
            .compile()
            .expect("failed to embed the Windows application icon");
    }
}
