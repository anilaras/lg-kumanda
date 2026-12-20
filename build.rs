// Windows'ta .exe dosyasına uygulama ikonunu ve sürüm bilgisini gömer.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "LG Kumanda");
        res.set("FileDescription", "LG Kumanda - LG NetCast TV remote");
        res.compile().expect("Windows kaynak dosyası derlenemedi");
    }
}
