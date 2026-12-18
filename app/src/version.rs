//! Usul's version as people see it: "27.1", "27.1.1" or "27.1-pre1". Cargo needs three numbers
//! (27.1.0), so a zero patch number is left out. Shared with the build script, which writes the
//! same text into the program's file properties.

pub fn text() -> String {
    let patch = env!("CARGO_PKG_VERSION_PATCH");
    let pre = env!("CARGO_PKG_VERSION_PRE");
    let mut text = format!(
        "{}.{}",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR")
    );
    if patch != "0" {
        text = format!("{text}.{patch}");
    }
    if !pre.is_empty() {
        text = format!("{text}-{pre}");
    }
    text
}
