//! QR code generation for the listener URL.

use qrcode::types::Color;
use qrcode::QrCode;

/// Returns `(width, modules)` where `modules` is row-major and `true` = dark.
pub fn qr_matrix(data: &str) -> Result<(usize, Vec<bool>), String> {
    let code = QrCode::new(data.as_bytes()).map_err(|e| format!("could not build QR code: {e}"))?;
    let width = code.width();
    let modules = code
        .to_colors()
        .into_iter()
        .map(|c| c == Color::Dark)
        .collect();
    Ok((width, modules))
}

/// A self-contained SVG QR code with a 4-module quiet zone.
pub fn qr_svg(data: &str, module_px: u32, dark: &str, light: &str) -> Result<String, String> {
    let (width, modules) = qr_matrix(data)?;
    let quiet = 4usize;
    let total = width + quiet * 2;
    let px = total as u32 * module_px;
    let mut svg = String::with_capacity(4096);
    svg.push_str(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {px} {px}" width="{px}" height="{px}" shape-rendering="crispEdges">"#
    ));
    svg.push_str(&format!(
        r#"<rect width="{px}" height="{px}" fill="{light}"/>"#
    ));
    svg.push_str(&format!(r#"<path fill="{dark}" d=""#));
    for (i, dark_module) in modules.iter().enumerate() {
        if !*dark_module {
            continue;
        }
        let x = (i % width + quiet) as u32 * module_px;
        let y = (i / width + quiet) as u32 * module_px;
        svg.push_str(&format!("M{x} {y}h{module_px}v{module_px}h-{module_px}z"));
    }
    svg.push_str(r#""/></svg>"#);
    Ok(svg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_matches_known_size() {
        let (width, modules) = qr_matrix("http://192.168.1.10:8765").unwrap();
        assert!(width >= 21);
        assert_eq!(modules.len(), width * width);
        assert!(modules.iter().any(|m| *m));
    }

    #[test]
    fn svg_contains_path() {
        let svg = qr_svg("http://localhost:8765", 8, "#0B1020", "#FFFFFF").unwrap();
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("<path"));
    }
}
