//! Typage: removing the blank margins of pages. The pages are drawn small, the paper is what colour
//! their corner has, and the same margins are cut on every page, so they stay one size.

use std::sync::Arc;

use pdfcraft_render::{PageRenderer, RenderConfig, RenderRequest};

use crate::{BoxSpec, Document, Edit, PageBox};

/// Pixels per point the pages are looked at in.
const SCALE: f32 = 0.75;
/// How far a channel may be from the paper's and still be paper.
const PAPER: u8 = 10;
/// Less than this on every side (points) is not worth a crop.
const LEAST: f64 = 2.0;

/// What is drawn on a page, in pixels: `[left, top, right, bottom]`, or `None` on a blank page.
fn drawn(rgba: &[u8], width: u32, height: u32) -> Option<[u32; 4]> {
    let paper: [u8; 4] = rgba.first_chunk().copied()?;
    let mut found: Option<[u32; 4]> = None;
    for (y, row) in (0..height).zip(rgba.chunks_exact(width.max(1) as usize * 4)) {
        for (x, px) in (0..width).zip(row.chunks_exact(4)) {
            if px.iter().zip(paper).any(|(a, b)| a.abs_diff(b) > PAPER) {
                let f = found.get_or_insert([x, y, x + 1, y + 1]);
                *f = [f[0].min(x), f[1].min(y), f[2].max(x + 1), f[3].max(y + 1)];
            }
        }
    }
    found
}

impl Document {
    /// The margins (left, bottom, right, top, in points from the media box) that are blank on all
    /// of `pages`, with `keep` points left around the content. `None` when nothing is drawn.
    fn blank_margins(&self, pages: &[usize], keep: f64) -> Option<[f64; 4]> {
        let boxes = self.page_boxes();
        let units = self.page_user_units();
        let config = RenderConfig { password: self.password.as_deref().map(Arc::from), ..Default::default() };
        let (shown, infos) = (self.display.clone(), &self.info.pages);
        let look = |pages: &[usize]| -> Option<[f64; 4]> {
            let mut renderer = PageRenderer::new(shown.clone(), config.clone());
            let mut least: Option<[f64; 4]> = None;
            for &page in pages {
                let (Some(info), Some(all)) = (infos.get(page), boxes.get(page)) else { continue };
                let shot = renderer.render(RenderRequest { page, scale: SCALE, ..Default::default() });
                // A page that can't be looked at keeps all it shows.
                let px = if shot.error.is_some() { Some([0, 0, 1, 1]) } else { drawn(&shot.rgba, shot.width, shot.height) };
                let (w, h) = if shot.error.is_some() { (1.0, 1.0) } else { (shot.width.max(1) as f32, shot.height.max(1) as f32) };
                let Some(px) = px else { continue };
                let at = |x: u32, y: u32| info.view_to_user(x as f32 / w * info.width, y as f32 / h * info.height).map(f64::from);
                let (a, b) = (at(px[0], px[1]), at(px[2], px[3]));
                let (media, unit) = (all[0], units.get(page).copied().filter(|u| *u > 0.0).unwrap_or(1.0));
                let m = [a[0].min(b[0]) - media[0], a[1].min(b[1]) - media[1], media[2] - a[0].max(b[0]), media[3] - a[1].max(b[1])];
                let m = m.map(|v| (v * unit - keep).max(0.0));
                least = Some(least.map_or(m, |l| std::array::from_fn(|i| l[i].min(m[i]))));
            }
            least
        };
        let workers = if cfg!(target_arch = "wasm32") { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get().min(6)) };
        let look = &look;
        if workers == 1 || pages.len() < 8 {
            return look(pages);
        }
        let found: Vec<Option<[f64; 4]>> = std::thread::scope(|s| {
            let jobs: Vec<_> = pages.chunks(pages.len().div_ceil(workers)).map(|part| s.spawn(move || look(part))).collect();
            // A part that failed cuts nothing.
            jobs.into_iter().map(|j| j.join().unwrap_or(Some([0.0; 4]))).collect()
        });
        found.into_iter().flatten().reduce(|a, b| std::array::from_fn(|i| a[i].min(b[i])))
    }

    /// The edit that crops `pages` to what is drawn on them, leaving `keep` points around it.
    /// `None` when there is no blank margin to cut.
    pub fn trim_margins(&self, pages: &[usize], keep: f64) -> Option<Edit> {
        let margins = self.blank_margins(pages, keep)?;
        let boxes = self.page_boxes();
        let units = self.page_user_units();
        let mut useful = false;
        let mut edits = Vec::new();
        for &page in pages {
            let unit = units.get(page).copied().filter(|u| *u > 0.0).unwrap_or(1.0);
            let (media, crop) = (boxes.get(page)?[0], boxes.get(page)?[1]);
            let now = [crop[0] - media[0], crop[1] - media[1], media[2] - crop[2], media[3] - crop[3]];
            useful |= margins.iter().zip(now).any(|(m, n)| m - n * unit > LEAST);
            edits.push(Edit::SetPageBox { pages: vec![page], which: PageBox::Crop, spec: BoxSpec::Margins(margins.map(|m| m / unit)) });
        }
        useful.then(|| Edit::Batch { label: "Remove white margins".into(), edits })
    }

    /// The edit that crops every page with the margins page `page` has now.
    pub fn crop_all_like(&self, page: usize) -> Option<Edit> {
        let boxes = self.page_boxes();
        let units = self.page_user_units();
        let unit = |p: usize| units.get(p).copied().filter(|u| *u > 0.0).unwrap_or(1.0);
        let (media, crop) = (boxes.get(page)?[0], boxes.get(page)?[1]);
        let m = [crop[0] - media[0], crop[1] - media[1], media[2] - crop[2], media[3] - crop[3]].map(|v| v.max(0.0) * unit(page));
        let edits = (0..boxes.len())
            .filter(|p| *p != page)
            .map(|p| Edit::SetPageBox { pages: vec![p], which: PageBox::Crop, spec: BoxSpec::Margins(m.map(|v| v / unit(p))) })
            .collect();
        Some(Edit::Batch { label: "Crop pages".into(), edits })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_margins_are_cut_and_the_crop_can_be_repeated() {
        let mut s = crate::Session::new();
        let blank = s.create_blank(300.0, 400.0, 2).unwrap();
        let id = s.open_new("two.pdf", blank).unwrap();
        assert!(s.get(id).unwrap().trim_margins(&[0, 1], 5.0).is_none(), "blank pages are left alone");
        let wm = crate::Watermark { text: "Hello".into(), font_size: 20.0, rotation: 0.0, ..Default::default() };
        s.apply(id, Edit::AddWatermark { pages: vec![1], settings: wm, replace: false, file: None }).unwrap();
        let edit = s.get(id).unwrap().trim_margins(&[0, 1], 5.0).expect("there are margins to cut");
        s.apply(id, edit).unwrap();
        let sizes: Vec<(f32, f32)> = s.get(id).unwrap().info.pages.iter().map(|p| (p.width, p.height)).collect();
        assert_eq!(sizes[0], sizes[1], "the pages stay one size");
        assert!(sizes[0].0 < 150.0 && sizes[0].1 < 100.0, "{sizes:?}");
        assert!(s.get(id).unwrap().trim_margins(&[0, 1], 5.0).is_none(), "nothing is left to cut");
        let rect = BoxSpec::Rect([50.0, 50.0, 250.0, 300.0]);
        s.apply(id, Edit::SetPageBox { pages: vec![0], which: PageBox::Crop, spec: rect }).unwrap();
        let edit = s.get(id).unwrap().crop_all_like(0).unwrap();
        s.apply(id, edit).unwrap();
        let p = &s.get(id).unwrap().info.pages;
        assert_eq!((p[1].width, p[1].height), (p[0].width, p[0].height));
    }
}
