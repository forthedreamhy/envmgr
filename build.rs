fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        #[cfg(target_os = "windows")]
        {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/icon.ico");
            res.set("ProductName", "EnvMgr");
            res.set("FileDescription", "EnvMgr — mise · uv 运行时与版本管理器");
            res.compile()
                .expect("failed to compile Windows icon resource");
        }
    }
}
