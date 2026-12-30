#![deny(unsafe_code)]

#[cfg(windows)]
fn build_windows_app_manifest() -> String {
    let assembly_ver = format!(
        "{}.{}.{}.0",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH")
    );
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="com.trihienkun.laucher" version="{assembly_ver}"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
      <supportedOS Id="{{1f676c76-80e1-4239-95bb-83d0f6d0da78}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
</assembly>
"#
    )
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/icons/icon.ico");

    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let ico_path = std::path::Path::new("../../assets/icons/icon.ico");
            let mut res = winresource::WindowsResource::new();
            if ico_path.is_file() {
                res.set_icon("../../assets/icons/icon.ico");
            }
            let manifest = build_windows_app_manifest();
            res.set_manifest(&manifest);
            res.set("ProductName", "TriHienKun Laucher");
            res.set(
                "FileDescription",
                "TriHienKun Laucher - Pure Rust 3D Minecraft Launcher",
            );
            res.set("CompanyName", "TriHienKun");
            res.set("LegalCopyright", "Copyright (c) TriHienKun");
            if let Err(err) = res.compile() {
                panic!("Failed compiling Windows resource manifest: {err}");
            }
        }
    }
}
