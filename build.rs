fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/ActivityManager.ico");
        println!("cargo:rerun-if-changed=assets/ActivityManager.rc");
        embed_resource::compile_for(
            "assets/ActivityManager.rc",
            ["activity-manager"],
            embed_resource::ParamsIncludeDirs(["assets"]),
        )
        .manifest_required()
        .expect("compile the Activity Manager executable icon");
    }
}
