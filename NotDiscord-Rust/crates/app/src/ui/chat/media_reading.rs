//! Keep a point inside the same attachment when text wraps or cards shrink.
//! One transient record for the active history, no URLs, pixels or per-row map.
use eframe::egui::{Id, Rect};

#[derive(Clone, Copy)]
struct Point {
    owner: Id,
    row: Id,
    card: Id,
    fraction: f32,
}

#[derive(Default)]
pub(in crate::ui) struct MediaReading {
    last: Option<Point>,
    requested: Option<Point>,
    scanning: Option<(Id, Id, f32)>,
    next_card: usize,
    pub(super) restored_y: Option<f32>,
}

impl MediaReading {
    pub(super) fn begin(&mut self, reflow: bool) {
        self.requested = self.last.take().filter(|_| reflow);
        self.restored_y = None;
    }

    pub(super) fn row(&mut self, owner: Id, row: Id, top: f32, candidate: bool, restoring: bool) {
        let target = restoring
            && self
                .requested
                .is_some_and(|p| p.owner == owner && p.row == row);
        self.scanning = (candidate || target).then_some((owner, row, top));
        self.next_card = 0;
    }

    pub(super) fn end_row(&mut self) {
        self.scanning = None;
    }

    pub(super) fn card(&mut self, url: &str, rect: Rect) {
        let Some((owner, row, top)) = self.scanning else {
            return;
        };
        let ordinal = self.next_card;
        self.next_card += 1;
        let requested = self.requested.filter(|p| p.owner == owner && p.row == row);
        let hit = rect.top() <= top && top < rect.bottom();
        if !hit && requested.is_none() {
            return;
        }
        let card = Id::new((url, ordinal));
        if let Some(p) = requested.filter(|p| p.card == card) {
            self.restored_y = Some(rect.top() + rect.height() * p.fraction);
        }
        if hit {
            self.last = Some(Point {
                owner,
                row,
                card,
                fraction: (top - rect.top()) / rect.height(),
            });
        }
    }
}
