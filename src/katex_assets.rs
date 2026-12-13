//! Bo tinh static KaTeX (offline) nhung vao binary qua include_bytes!.
//! Phuc vu qua duong dan /vendor/katex/... - khong can Internet trong phong may.

/// Tra ve noi dung tep tinh KaTeX (css/js/fonts woff2) neu duong dan khop.
pub fn get(path: &str) -> Option<&'static [u8]> {
    match path {
        "vendor/katex/contrib/auto-render.min.js" => Some(include_bytes!("../assets/vendor/katex/contrib/auto-render.min.js")),
        "vendor/katex/fonts/KaTeX_AMS-Regular.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_AMS-Regular.woff2")),
        "vendor/katex/fonts/KaTeX_Caligraphic-Bold.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Caligraphic-Bold.woff2")),
        "vendor/katex/fonts/KaTeX_Caligraphic-Regular.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Caligraphic-Regular.woff2")),
        "vendor/katex/fonts/KaTeX_Fraktur-Bold.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Fraktur-Bold.woff2")),
        "vendor/katex/fonts/KaTeX_Fraktur-Regular.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Fraktur-Regular.woff2")),
        "vendor/katex/fonts/KaTeX_Main-Bold.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Main-Bold.woff2")),
        "vendor/katex/fonts/KaTeX_Main-BoldItalic.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Main-BoldItalic.woff2")),
        "vendor/katex/fonts/KaTeX_Main-Italic.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Main-Italic.woff2")),
        "vendor/katex/fonts/KaTeX_Main-Regular.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Main-Regular.woff2")),
        "vendor/katex/fonts/KaTeX_Math-BoldItalic.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Math-BoldItalic.woff2")),
        "vendor/katex/fonts/KaTeX_Math-Italic.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Math-Italic.woff2")),
        "vendor/katex/fonts/KaTeX_SansSerif-Bold.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_SansSerif-Bold.woff2")),
        "vendor/katex/fonts/KaTeX_SansSerif-Italic.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_SansSerif-Italic.woff2")),
        "vendor/katex/fonts/KaTeX_SansSerif-Regular.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_SansSerif-Regular.woff2")),
        "vendor/katex/fonts/KaTeX_Script-Regular.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Script-Regular.woff2")),
        "vendor/katex/fonts/KaTeX_Size1-Regular.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Size1-Regular.woff2")),
        "vendor/katex/fonts/KaTeX_Size2-Regular.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Size2-Regular.woff2")),
        "vendor/katex/fonts/KaTeX_Size3-Regular.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Size3-Regular.woff2")),
        "vendor/katex/fonts/KaTeX_Size4-Regular.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Size4-Regular.woff2")),
        "vendor/katex/fonts/KaTeX_Typewriter-Regular.woff2" => Some(include_bytes!("../assets/vendor/katex/fonts/KaTeX_Typewriter-Regular.woff2")),
        "vendor/katex/katex.min.css" => Some(include_bytes!("../assets/vendor/katex/katex.min.css")),
        "vendor/katex/katex.min.js" => Some(include_bytes!("../assets/vendor/katex/katex.min.js")),
        _ => None,
    }
}

/// MIME type theo mo rong tep.
pub fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn katex_core_assets_present() {
        assert!(get("vendor/katex/katex.min.js").is_some());
        assert!(get("vendor/katex/katex.min.css").is_some());
        assert!(get("vendor/katex/contrib/auto-render.min.js").is_some());
        let n = get("vendor/katex/fonts/KaTeX_Main-Regular.woff2").map(|b| b.len()).unwrap_or(0);
        assert!(n > 1000, "font KaTeX_Main-Regular.woff2 thieu hoac qua nho: {n}");
    }

    #[test]
    fn unknown_katex_path_is_none() {
        assert!(get("vendor/katex/nope.js").is_none());
        assert!(get("app.js").is_none());
    }
}
