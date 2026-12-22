//! Traps on plates rendered from a PDF, with the renderer's own anti-aliasing.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use craft_prepress::{Options, Plates, Process, plates};
use designcraft_trap::{TrapArea, TrapInk, TrapInkType, TrapJob, TrapSettings, Trapper};

const C: usize = 0;
const M: usize = 1;
const Y: usize = 2;
const K: usize = 3;

/// The plates of a 24 x 24 pt page with this content, at 600 dpi.
fn render(content: &str) -> Plates {
    let pdf = format!(
        "%PDF-1.7\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n\
         2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
         3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 24 24] /Contents 4 0 R /Resources << >> >> endobj\n\
         4 0 obj << /Length {} >> stream\n{content}\nendstream endobj\ntrailer << /Root 1 0 R >>\n%%EOF",
        content.len()
    );
    let plates = plates(pdf.as_bytes(), 0, 600.0, &Options::default()).unwrap();
    assert_eq!((plates.width, plates.height), (200, 200));
    plates
}

/// The plates trapped 2 pixels wide, 4 at black.
fn trap(plates: &Plates) -> Vec<Vec<u8>> {
    let inks =
        Process::ALL.iter().map(|p| TrapInk { density: p.neutral_density(), ink_type: TrapInkType::Normal, order: p.index() as u16 }).collect();
    let mut job = TrapJob::new(plates.width, plates.height, inks);
    let settings = TrapSettings { width: 2, black_width: 4, ..TrapSettings::default() };
    job.areas.push(TrapArea { x0: 0, y0: 0, x1: plates.width, y1: plates.height, settings: Some(settings) });
    let planes: Vec<&[u8]> = plates.planes.iter().map(Vec::as_slice).collect();
    Trapper::new(job).unwrap().push(&planes, None).unwrap().planes
}

#[test]
fn no_light_seam_is_left_between_two_shapes_wherever_their_edge_falls() {
    for tenth in 0..12 {
        // Steps of a twelfth of a pixel, along the rows and across them.
        let at = 12.0 + f64::from(tenth) * 0.01;
        let upright = (format!("0 0 {at} 24 re"), format!("{at} 0 24 24 re"));
        let slanted = (format!("0 0 m {at} 0 l {} 24 l 0 24 l h", at + 5.0), format!("24 0 m {at} 0 l {} 24 l 24 24 l h", at + 5.0));
        for (left, right) in [upright, slanted] {
            // As painted plainly, and as many programs write it: clipped to the shape's own outline.
            for clip in [false, true] {
                let shape = |path: &str| if clip { format!("q {path} W n {path} f Q") } else { format!("{path} f") };
                let page = render(&format!("0 0 1 0 k {} 1 0 0 0 k {}", shape(&left), shape(&right)));
                let trapped = trap(&page);
                let lightest = trapped[C].iter().zip(&trapped[Y]).map(|(c, y)| c.max(y)).min().unwrap();
                assert!(*lightest > 225, "edge at {at}, {left}, clipped {clip}: a pixel with {lightest} of either ink");
                let both = trapped[C].iter().zip(&trapped[Y]).filter(|(c, y)| **c == 255 && **y == 255).count();
                assert!(both >= 200, "edge at {at}, {left}, clipped {clip}: {both} pixels of overlap");
            }
        }
    }
}

#[test]
fn fine_dark_lines_keep_their_weight_on_a_lighter_ground() {
    for width in [0.04, 0.08, 0.12, 0.16, 0.2, 0.3] {
        let lines = format!(
            "{width} w 3.03 0 m 3.03 24 l S 6.07 0 m 6.07 24 l S 0 5.05 m 24 5.05 l S 8 0 m 13 24 l S 10 0 m 24 14 l S \
             20 18 m 20 20.2 18.2 22 16 22 c 13.8 22 12 20.2 12 18 c 12 15.8 13.8 14 16 14 c 18.2 14 20 15.8 20 18 c h S"
        );
        for (color, inks) in [("0 0 0 1 K", vec![K]), ("0 1 1 0 K", vec![M, Y])] {
            let page = render(&format!("1 0 0 0 k 0 0 24 24 re f {color} {lines}"));
            let trapped = trap(&page);
            for ink in inks {
                assert!(page.planes[ink].iter().any(|t| *t > 0));
                assert_eq!(trapped[ink], page.planes[ink], "lines {width} pt wide, {color}, ink {ink}");
            }
        }
    }
}
