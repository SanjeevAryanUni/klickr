fn main() {
    println!("cargo:rerun-if-changed=assets/klickr.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/klickr.ico");
        res.set_manifest(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity
          type="win32"
          name="Microsoft.Windows.Common-Controls"
          version="6.0.0.0"
          processorArchitecture="*"
          publicKeyToken="6595b64144ccf1df"
          language="*"/>
    </dependentAssembly>
  </dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#,
        );
        // On a Windows host a resource failure is fatal (icon/manifest are
        // part of the shipped binary). Cross-checking from Linux/macOS has
        // no rc.exe/windres, so warn instead of panicking — that keeps
        // `cargo check --target x86_64-pc-windows-gnu` usable in CI.
        let host_is_windows = std::env::var("HOST")
            .map(|host| host.contains("windows"))
            .unwrap_or(false);
        match res.compile() {
            Ok(()) => {}
            Err(err) if host_is_windows => {
                panic!("failed to compile Windows resources: {err}");
            }
            Err(err) => {
                println!("cargo:warning=skipping Windows resources on non-Windows host: {err}");
            }
        }
    }
}
