//! The version this binary reports in `hello`. Inside `RunDev.app/Contents/Resources/` it is the app's
//! `CFBundleShortVersionString`, so an app update visibly updates the daemon too (U12); anywhere else it is
//! the crate version.

use std::sync::OnceLock;

pub fn current() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION
        .get_or_init(|| bundle_version().unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string()))
}

fn bundle_version() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let resources = exe.parent()?;
    let contents = resources.parent()?;
    if resources.file_name()? != "Resources" || contents.file_name()? != "Contents" {
        return None;
    }
    plist_string(
        &std::fs::read_to_string(contents.join("Info.plist")).ok()?,
        "CFBundleShortVersionString",
    )
}

/// The string value after `<key>name</key>` in an XML plist.
fn plist_string(plist: &str, name: &str) -> Option<String> {
    let after = &plist[plist.find(&format!("<key>{name}</key>"))?..];
    let start = after.find("<string>")? + "<string>".len();
    let end = after[start..].find("</string>")?;
    let value = after[start..start + end].trim();
    (!value.is_empty()).then(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_short_version_string() {
        let plist = "<dict><key>CFBundleVersion</key><string>7</string>\n<key>CFBundleShortVersionString</key>\n<string>0.4.1</string></dict>";
        assert_eq!(
            plist_string(plist, "CFBundleShortVersionString").as_deref(),
            Some("0.4.1")
        );
        assert_eq!(plist_string(plist, "Missing"), None);
    }
}
