pub mod app;
pub mod commands;
pub mod config;
pub mod editor;
pub mod event;
pub mod explore;
pub mod git;
pub mod shell;
pub mod syntax;
pub mod theme;
pub mod ui;
pub mod watcher;
pub mod web;

pub fn open_default_browser(url: &str) -> std::io::Result<()> {
    if !git::is_safe_http_url(url) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Only http:// and https:// URLs can be opened",
        ));
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(url).spawn()?;
        Ok(())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let opener = if std::env::var_os("TERMUX_VERSION").is_some() {
            "termux-open-url"
        } else {
            "xdg-open"
        };
        std::process::Command::new(opener).arg(url).spawn()?;
        Ok(())
    }
}
