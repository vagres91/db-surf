fn main() {
    // The icon Explorer shows for Surf.exe.
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/surf.ico");
        r.set("ProductName", "Surf");
        r.set("FileDescription", "Surf");
        let _ = r.compile();
    }
}
