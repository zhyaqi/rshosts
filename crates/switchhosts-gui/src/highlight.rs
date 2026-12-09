use eframe::egui::{self, text::LayoutJob, Color32, FontId, TextFormat};

use crate::theme::Palette;

pub fn hosts_layouter(text: &str, ui: &egui::Ui) -> LayoutJob {
    let palette = Palette::current(ui.ctx());
    let font = FontId::monospace(13.0);
    let base = palette.ink;
    let comment = palette.faint;
    let ip = palette.accent;
    let domain = if palette.dark {
        Color32::from_rgb(79, 209, 139)
    } else {
        Color32::from_rgb(31, 157, 85)
    };
    let mut job = LayoutJob::default();

    for line in text.split_inclusive('\n') {
        let line_text = line.strip_suffix('\n').unwrap_or(line);
        let has_newline = line.ends_with('\n');
        let trimmed = line_text.trim_start();
        if trimmed.starts_with('#') {
            append(&mut job, line, comment, &font);
        } else {
            let indent_len = line_text.len() - trimmed.len();
            append(&mut job, &line_text[..indent_len], base, &font);
            let Some(space) = trimmed.find(char::is_whitespace) else {
                append(&mut job, trimmed, base, &font);
                if has_newline {
                    append(&mut job, "\n", base, &font);
                }
                continue;
            };
            append(&mut job, &trimmed[..space], ip, &font);
            let remainder = &trimmed[space..];
            let domain_part = remainder.split('#').next().unwrap_or(remainder);
            append(&mut job, domain_part, domain, &font);
            if domain_part.len() < remainder.len() {
                append(&mut job, &remainder[domain_part.len()..], comment, &font);
            }
            if has_newline {
                append(&mut job, "\n", base, &font);
            }
        }
    }
    job
}

fn append(job: &mut LayoutJob, text: &str, color: Color32, font: &FontId) {
    if text.is_empty() {
        return;
    }
    job.append(
        text,
        0.0,
        TextFormat {
            font_id: font.clone(),
            color,
            ..Default::default()
        },
    );
}
