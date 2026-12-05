// exe 파일 속성(우클릭 → 속성 → 자세히)에 제품 정보를 넣는다. 버전은 Cargo.toml에서 가져온다.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set("ProductName", "에코 컨트롤러")
            .set("FileDescription", "에코 컨트롤러 - 마이크 에코·리버브")
            .set("CompanyName", "dbtn259")
            .set("LegalCopyright", "Copyright (c) 2026 dbtn259 · MIT License")
            .set("OriginalFilename", "EchoController.exe")
            .set("Comments", "https://github.com/dbtn259/EchoController")
            .set_language(0x0412); // 한국어
        res.compile().expect("리소스 컴파일 실패(rc.exe 필요: Windows SDK)");
    }
}
