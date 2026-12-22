use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    CreatePen, CreateSolidBrush, DeleteObject, Ellipse, GetStockObject, LineTo, MoveToEx,
    RoundRect, SelectObject, HDC, NULL_BRUSH, PS_SOLID,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Copy,
    Check,
    Pin { active: bool },
    Close,
    Save,
    Preview,
    Undo,
    Pen,
    Rect,
    Blur,
    Crop,
}

/// Draws crisp, featherlight minimalist 1.5px-style vector icons centered inside `rc`.
/// Zero external icon assets, zero emoji font inconsistencies, razor-sharp at any DPI!
pub unsafe fn draw_icon(hdc: HDC, rc: &RECT, kind: IconKind, color: u32, dpi: i32) {
    let sc = |v: f32| ((v * dpi as f32) / 96.0).round() as i32;
    let cx = (rc.left + rc.right) / 2;
    let cy = (rc.top + rc.bottom) / 2;
    let stroke = if dpi >= 144 { 2 } else { 1 };

    let pen = CreatePen(PS_SOLID, stroke, COLORREF(color));
    let old_pen = SelectObject(hdc, pen);
    let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));

    match kind {
        IconKind::Copy => {
            // Minimalist overlapping rounded squares (Lucide Copy)
            let s = sc(8.0).max(6);
            let off = sc(2.5).max(2);
            let rad = sc(2.5).max(2);
            // Back square (top-left)
            let bx = cx - s / 2 - off / 2;
            let by = cy - s / 2 - off / 2;
            let _ = MoveToEx(hdc, bx, by + s - sc(2.0), None);
            let _ = LineTo(hdc, bx, by + 1);
            let _ = LineTo(hdc, bx + 1, by);
            let _ = LineTo(hdc, bx + s - sc(2.0), by);
            // Front square (bottom-right)
            let fx = cx - s / 2 + off / 2;
            let fy = cy - s / 2 + off / 2;
            let _ = RoundRect(hdc, fx, fy, fx + s, fy + s, rad, rad);
        }
        IconKind::Check => {
            // Crisp clean checkmark
            let w = sc(5.0).max(4);
            let _ = MoveToEx(hdc, cx - w, cy, None);
            let _ = LineTo(hdc, cx - w / 3, cy + w - 1);
            let _ = LineTo(hdc, cx + w + 1, cy - w + 1);
            // Subtle second stroke for crispness
            let _ = MoveToEx(hdc, cx - w, cy + 1, None);
            let _ = LineTo(hdc, cx - w / 3, cy + w);
            let _ = LineTo(hdc, cx + w + 1, cy - w + 2);
        }
        IconKind::Pin { active } => {
            // Minimalist clean pushpin (upright when pinned, tilted when unpinned)
            let h = sc(5.0).max(4);
            if active {
                let fill = CreateSolidBrush(COLORREF(color));
                let prev_b = SelectObject(hdc, fill);
                let _ = RoundRect(hdc, cx - sc(3.5), cy - h, cx + sc(3.5), cy - 1, 2, 2);
                let _ = SelectObject(hdc, prev_b);
                let _ = DeleteObject(fill);
                let _ = MoveToEx(hdc, cx - sc(4.5), cy, None);
                let _ = LineTo(hdc, cx + sc(4.5) + 1, cy);
                let _ = MoveToEx(hdc, cx, cy, None);
                let _ = LineTo(hdc, cx, cy + h + 1);
            } else {
                // Airy diagonal minimalist pin
                let _ = MoveToEx(hdc, cx - 1, cy - h, None);
                let _ = LineTo(hdc, cx + h, cy + 1);
                let _ = MoveToEx(hdc, cx + 1, cy - h + 2, None);
                let _ = LineTo(hdc, cx - sc(2.0), cy - 1);
                let _ = LineTo(hdc, cx + 1, cy + sc(2.0));
                let _ = LineTo(hdc, cx + h - 2, cy - 1);
                // Needle tail
                let _ = MoveToEx(hdc, cx - 1, cy + 1, None);
                let _ = LineTo(hdc, cx - h, cy + h);
            }
        }
        IconKind::Close => {
            // Airy, thin, perfectly centered X
            let r = sc(4.0).max(3);
            let _ = MoveToEx(hdc, cx - r, cy - r, None);
            let _ = LineTo(hdc, cx + r + 1, cy + r + 1);
            let _ = MoveToEx(hdc, cx + r, cy - r, None);
            let _ = LineTo(hdc, cx - r - 1, cy + r + 1);
        }
        IconKind::Save => {
            // Minimalist download/save arrow into slim tray
            let r = sc(4.5).max(4);
            let _ = MoveToEx(hdc, cx, cy - r, None);
            let _ = LineTo(hdc, cx, cy + sc(2.0));
            let _ = MoveToEx(hdc, cx - sc(3.0), cy - 1, None);
            let _ = LineTo(hdc, cx, cy + sc(2.0));
            let _ = LineTo(hdc, cx + sc(3.0) + 1, cy - 1);
            // Tray base
            let _ = MoveToEx(hdc, cx - r, cy + sc(2.0), None);
            let _ = LineTo(hdc, cx - r, cy + r);
            let _ = LineTo(hdc, cx + r, cy + r);
            let _ = LineTo(hdc, cx + r, cy + sc(2.0) - 1);
        }
        IconKind::Preview => {
            // Minimalist airy eye icon
            let rx = sc(5.5).max(4);
            let ry = sc(3.5).max(3);
            let _ = Ellipse(hdc, cx - rx, cy - ry, cx + rx + 1, cy + ry + 1);
            let pr = sc(1.6).max(1);
            let fill = CreateSolidBrush(COLORREF(color));
            let pb = SelectObject(hdc, fill);
            let _ = Ellipse(hdc, cx - pr, cy - pr, cx + pr + 1, cy + pr + 1);
            let _ = SelectObject(hdc, pb);
            let _ = DeleteObject(fill);
        }
        IconKind::Undo => {
            // Clean curved back-arrow
            let r = sc(4.5).max(4);
            let _ = MoveToEx(hdc, cx - r, cy - 1, None);
            let _ = LineTo(hdc, cx + sc(2.0), cy - 1);
            let _ = LineTo(hdc, cx + r, cy + 1);
            let _ = LineTo(hdc, cx + r, cy + sc(3.5));
            let _ = LineTo(hdc, cx - sc(1.0), cy + sc(3.5));
            // Arrowhead
            let _ = MoveToEx(hdc, cx - r + sc(3.0), cy - sc(3.5), None);
            let _ = LineTo(hdc, cx - r, cy - 1);
            let _ = LineTo(hdc, cx - r + sc(3.0), cy + sc(2.0));
        }
        IconKind::Pen => {
            let r = sc(4.5).max(4);
            let _ = MoveToEx(hdc, cx - r, cy + r, None);
            let _ = LineTo(hdc, cx + r - 1, cy - r + 1);
            let _ = MoveToEx(hdc, cx - r + 1, cy + r, None);
            let _ = LineTo(hdc, cx + r, cy - r + 2);
            let _ = MoveToEx(hdc, cx - r, cy + r, None);
            let _ = LineTo(hdc, cx - r + sc(2.5), cy + r);
        }
        IconKind::Rect => {
            let rx = sc(5.0).max(4);
            let ry = sc(3.8).max(3);
            let _ = RoundRect(hdc, cx - rx, cy - ry, cx + rx, cy + ry, 2, 2);
        }
        IconKind::Blur => {
            // Minimalist 2x2 mosaic grid dots
            let fill = CreateSolidBrush(COLORREF(color));
            let pb = SelectObject(hdc, fill);
            let d = sc(3.0).max(2);
            let g = sc(1.5).max(1);
            let coords = [
                (cx - d - g / 2, cy - d - g / 2),
                (cx + g / 2 + 1, cy - d - g / 2),
                (cx - d - g / 2, cy + g / 2 + 1),
                (cx + g / 2 + 1, cy + g / 2 + 1),
            ];
            for (x, y) in coords {
                let _ = RoundRect(hdc, x, y, x + d, y + d, 1, 1);
            }
            let _ = SelectObject(hdc, pb);
            let _ = DeleteObject(fill);
        }
        IconKind::Crop => {
            let r = sc(4.5).max(4);
            let _ = MoveToEx(hdc, cx - sc(2.5), cy - r, None);
            let _ = LineTo(hdc, cx - sc(2.5), cy + sc(2.5));
            let _ = LineTo(hdc, cx + r, cy + sc(2.5));
            let _ = MoveToEx(hdc, cx - r, cy - sc(2.5), None);
            let _ = LineTo(hdc, cx + sc(2.5), cy - sc(2.5));
            let _ = LineTo(hdc, cx + sc(2.5), cy + r);
        }
    }

    let _ = SelectObject(hdc, old_brush);
    let _ = SelectObject(hdc, old_pen);
    let _ = DeleteObject(pen);
}
