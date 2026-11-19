//! The Systems page: the carousel of systems, and the layouts that list the
//! games of one system. Every list layout reads and moves the same focus (an
//! index into the system's filtered games), so switching layouts keeps the
//! focused game. A layout is data here (its id, label, what Y and the
//! triggers do, how a direction moves the focus) plus its geometry in rem;
//! its renderer is a module of `view::systems`.
//!
//! Adding a layout takes a variant of [`SystemListLayout`] with its entries
//! in the `match`es below, a geometry method on [`Metrics`], a renderer in
//! `view::systems` and its strings.

use gpui_kit::SharedString;
use irori_ui::i18n::t;

use super::home::Dir;
use super::{FOCUS_SCALE, GRID_FOCUS_SCALE, Metrics, TILE_GAP, grid_step};
use super::{GridStep, shape_scale};

/// How a system's games are laid out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SystemListLayout {
    /// Titles in a column beside the focused game's details.
    #[default]
    List,
    /// Covers in a grid with filter chips and a letter rail.
    Grid,
    /// The focused game's art, title and description over a strip of covers.
    Spotlight,
}

/// What Y does on a system's game list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YAction {
    /// Change the focused game's emulator.
    Emulator,
    /// Change the sort order.
    Sort,
    /// Open the game's page.
    GamePage,
}

/// What the triggers do on a system's game list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerAction {
    /// Jump to the previous or next letter.
    Letters,
    /// Change the filter chip.
    Filters,
    /// Nothing; the triggers stay unhandled.
    None,
}

impl SystemListLayout {
    pub const ALL: [SystemListLayout; 3] = [
        SystemListLayout::List,
        SystemListLayout::Grid,
        SystemListLayout::Spotlight,
    ];

    /// The id in settings.
    pub fn id(self) -> &'static str {
        match self {
            SystemListLayout::List => "list",
            SystemListLayout::Grid => "grid",
            SystemListLayout::Spotlight => "spotlight",
        }
    }

    pub fn from_id(id: &str) -> Option<SystemListLayout> {
        Self::ALL.into_iter().find(|l| l.id() == id)
    }

    /// The layout a setting names; the list for anything unknown.
    pub fn from_setting(id: &str) -> SystemListLayout {
        Self::from_id(id).unwrap_or_default()
    }

    pub fn label(self) -> SharedString {
        t(match self {
            SystemListLayout::List => "bigpicture.systems.layout.list",
            SystemListLayout::Grid => "bigpicture.systems.layout.grid",
            SystemListLayout::Spotlight => "bigpicture.systems.layout.spotlight",
        })
    }

    pub fn icon(self) -> gpui_kit::assets::IconName {
        use gpui_kit::assets::IconName;
        match self {
            SystemListLayout::List => IconName::List,
            SystemListLayout::Grid => IconName::LayoutGrid,
            SystemListLayout::Spotlight => IconName::GalleryHorizontal,
        }
    }

    pub fn y_action(self) -> YAction {
        match self {
            SystemListLayout::List => YAction::Emulator,
            SystemListLayout::Grid => YAction::Sort,
            SystemListLayout::Spotlight => YAction::GamePage,
        }
    }

    pub fn triggers(self) -> TriggerAction {
        match self {
            SystemListLayout::List => TriggerAction::Letters,
            SystemListLayout::Grid => TriggerAction::Filters,
            SystemListLayout::Spotlight => TriggerAction::None,
        }
    }

    /// Where `dir` leads from game `ix` of `len`, `cols` wide where the
    /// layout has columns. `None` at an edge, which leaves the direction
    /// unhandled so a controller moves on to the controls around.
    pub fn step(self, dir: Dir, ix: usize, len: usize, cols: usize) -> Option<usize> {
        let to = |step| grid_step(ix, len, cols.max(1), step);
        match (self, dir) {
            (SystemListLayout::List, Dir::Up) => to(GridStep::Left),
            (SystemListLayout::List, Dir::Down) => to(GridStep::Right),
            (SystemListLayout::Spotlight, Dir::Left) => to(GridStep::Left),
            (SystemListLayout::Spotlight, Dir::Right) => to(GridStep::Right),
            (SystemListLayout::Grid, Dir::Up) => to(GridStep::Up),
            (SystemListLayout::Grid, Dir::Down) => to(GridStep::Down),
            (SystemListLayout::Grid, Dir::Left) => to(GridStep::Left),
            (SystemListLayout::Grid, Dir::Right) => to(GridStep::Right),
            _ => None,
        }
    }
}

// ---- the carousel of systems ------------------------------------------------

/// The Systems page's carousel: tiles of systems, the focused one larger.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Carousel {
    /// Title, count and the Collections/Consoles switch above.
    pub header: f32,
    pub tile_w: f32,
    pub tile_h: f32,
    pub focus_w: f32,
    pub focus_h: f32,
    pub gap: f32,
    /// The page dots under the carousel.
    pub dots: f32,
    /// Name, facts and chips under the dots, and the last played strip.
    pub info: f32,
    /// Width of a last played cover.
    pub recent: f32,
}

impl Metrics {
    pub fn carousel(&self) -> Carousel {
        let header = if self.compact { 4.0 } else { 6.25 };
        let info = if self.compact { 6.5 } else { 11.5 };
        let dots = 1.75;
        let room = self.area() - header - info - dots;
        let focus_h = room.clamp(9.0, 22.5 * self.size.max(0.75));
        let tile_h = focus_h * 0.8;
        let tile_w = tile_h * 0.76;
        let focus_w = (focus_h * 0.78).max(tile_w * 1.1);
        Carousel {
            header,
            tile_w,
            tile_h,
            focus_w,
            focus_h,
            gap: 1.5,
            dots,
            info,
            recent: (info - 3.0).max(3.5) * 0.74,
        }
    }
}

impl Carousel {
    /// Height of the band the tiles move in.
    pub fn band(&self) -> f32 {
        self.focus_h
    }

    /// The width of the tile `offset` places from the focused one (a
    /// fraction while the focus moves): the focused one's, falling to a
    /// resting tile's one place away.
    pub fn width_at(&self, offset: f32) -> f32 {
        lerp(self.focus_w, self.tile_w, offset.abs().min(1.0))
    }

    pub fn height_at(&self, offset: f32) -> f32 {
        lerp(self.focus_h, self.tile_h, offset.abs().min(1.0))
    }

    /// The centre of the tile `offset` places from the focused one, with
    /// the focused one at `0`. Neighbours keep the gap to the focused tile
    /// whatever its size.
    pub fn center_at(&self, offset: f32) -> f32 {
        let slot = self.tile_w + self.gap;
        let extra = (self.focus_w - self.tile_w) / 2.0;
        offset * slot + offset.clamp(-1.0, 1.0) * extra
    }

    /// Where the focused tile's centre sits when the focus is at tile `p` of
    /// `n` in a band `width` wide: the middle, but the first tile never
    /// leaves empty room at the left edge nor the last at the right. When
    /// all tiles fit they start at the left edge.
    pub fn anchor(&self, p: f32, n: usize, width: f32, gutter: f32) -> f32 {
        let last = (n.max(1) - 1) as f32;
        // The furthest right the focus may sit before the first tile leaves
        // room at the left edge, and the furthest left before the last tile
        // leaves room at the right.
        let left_limit = gutter - self.center_at(-p) + self.width_at(-p) / 2.0;
        let right_limit = width - gutter - self.center_at(last - p) - self.width_at(last - p) / 2.0;
        let group = (self.center_at(last - p) + self.width_at(last - p) / 2.0)
            - (self.center_at(-p) - self.width_at(-p) / 2.0);
        if group <= width - 2.0 * gutter {
            // Every tile fits: they start at the left edge.
            return left_limit;
        }
        (width / 2.0).max(right_limit).min(left_limit)
    }

    /// Tiles to build on each side of the focused one for a band `width`
    /// wide.
    pub fn side(&self, width: f32) -> usize {
        ((width / 2.0 / (self.tile_w + self.gap)).ceil() as usize + 1).max(2)
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

// ---- list ---------------------------------------------------------------------

/// The list layout: titles on the left, the focused game's details right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct List {
    pub row: f32,
    /// Titles that fit whole.
    pub rows_shown: usize,
    pub list_w: f32,
    pub panel_w: f32,
    pub cover_w: f32,
    pub cover_h: f32,
    pub header: f32,
}

impl Metrics {
    pub fn system_list(&self) -> List {
        let header = if self.compact { 3.5 } else { 5.0 };
        let row = if self.compact { 2.5 } else { 3.0 };
        let height = self.area() - header;
        let inner = self.width - 2.0 * self.gutter;
        let list_w = (inner * 0.45).min(44.0 * self.size.max(1.0));
        let panel_w = inner - list_w - 3.0;
        let cover_h = (height * 0.42).min(panel_w * 0.5 * self.ratio);
        List {
            row,
            rows_shown: ((height / row).floor() as usize).max(1),
            list_w,
            panel_w,
            cover_w: cover_h / self.ratio,
            cover_h,
            header,
        }
    }
}

// ---- grid ---------------------------------------------------------------------

/// Space around the grid's covers inside its clip, so the focused cover's
/// scale, lift and glow never meet an edge, in rem.
pub const GRID_INSET: f32 = 1.5;
/// Width of the letter rail at the grid's right edge.
pub const RAIL: f32 = 3.0;

/// The grid layout: chips, covers, a letter rail and the focused game's
/// summary below.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SystemGrid {
    pub header: f32,
    pub chips: f32,
    pub summary: f32,
    pub cols: usize,
    pub tile: f32,
    pub row: f32,
    pub rows_shown: usize,
}

impl Metrics {
    pub fn system_grid(&self) -> SystemGrid {
        let header = if self.compact { 3.25 } else { 4.5 };
        let chips = 3.25;
        let summary = if self.compact { 3.5 } else { 6.5 };
        // Room above the first row for the focused cover to rise and glow.
        let height = self.area() - header - chips - summary - GRID_INSET;
        let limit = shape_scale(self.ratio);
        // Two whole rows fit when the covers are no larger than this.
        let fit = (height / 2.0 - TILE_GAP) / (self.ratio * GRID_FOCUS_SCALE);
        let target = fit.min(9.0 * limit * self.size).max(4.0 * limit);
        let room = self.width - 2.0 * self.gutter - RAIL + TILE_GAP;
        let cols = ((room / (target * GRID_FOCUS_SCALE + TILE_GAP)).floor() as usize).max(2);
        let tile = ((room / cols as f32 - TILE_GAP) / GRID_FOCUS_SCALE)
            .min(target.max(fit.min(target * 1.15)));
        let row = tile * self.ratio * GRID_FOCUS_SCALE + TILE_GAP;
        SystemGrid {
            header,
            chips,
            summary,
            cols,
            tile,
            row,
            rows_shown: ((height / row).floor() as usize).max(1),
        }
    }
}

// ---- spotlight ---------------------------------------------------------------

/// The spotlight layout: the game's art with its details over a strip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SystemSpotlight {
    pub tile: f32,
    /// Height of the strip of covers.
    pub strip: f32,
    /// Height of the details above it.
    pub hero: f32,
    pub lines: usize,
}

impl Metrics {
    pub fn system_spotlight(&self) -> SystemSpotlight {
        let area = self.area();
        let limit = shape_scale(self.ratio);
        let tile = ((area * 0.3 - TILE_GAP) / (self.ratio * FOCUS_SCALE))
            .min(8.5 * limit * self.size)
            .max(3.5 * limit);
        let strip = tile * self.ratio * FOCUS_SCALE + TILE_GAP;
        SystemSpotlight {
            tile,
            strip,
            hero: area - strip,
            lines: if self.compact { 2 } else { 4 },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_ids_round_trip_and_unknown_reads_as_the_list() {
        for layout in SystemListLayout::ALL {
            assert_eq!(SystemListLayout::from_id(layout.id()), Some(layout));
        }
        assert_eq!(SystemListLayout::from_setting(""), SystemListLayout::List);
        assert_eq!(
            SystemListLayout::from_setting("nonsense"),
            SystemListLayout::List
        );
    }

    #[test]
    fn each_layout_moves_along_its_own_axis_and_stops_at_edges() {
        use SystemListLayout::*;
        assert_eq!(List.step(Dir::Down, 2, 5, 1), Some(3));
        assert_eq!(List.step(Dir::Up, 0, 5, 1), None);
        assert_eq!(List.step(Dir::Down, 4, 5, 1), None);
        assert_eq!(List.step(Dir::Right, 2, 5, 1), None);
        assert_eq!(Spotlight.step(Dir::Right, 2, 5, 1), Some(3));
        assert_eq!(Spotlight.step(Dir::Left, 0, 5, 1), None);
        assert_eq!(Spotlight.step(Dir::Down, 2, 5, 1), None);
        // 0 1 2
        // 3 4
        assert_eq!(Grid.step(Dir::Down, 1, 5, 3), Some(4));
        assert_eq!(Grid.step(Dir::Down, 2, 5, 3), Some(4));
        assert_eq!(Grid.step(Dir::Up, 4, 5, 3), Some(1));
        assert_eq!(Grid.step(Dir::Up, 1, 5, 3), None);
        assert_eq!(Grid.step(Dir::Right, 2, 5, 3), Some(3));
        assert_eq!(Grid.step(Dir::Left, 0, 5, 3), None);
        assert_eq!(Grid.step(Dir::Down, 0, 0, 3), None);
    }

    #[test]
    fn carousel_neighbours_keep_their_gap_to_the_focused_tile() {
        let m = Metrics::new(90.0, 56.25);
        let c = m.carousel();
        let right_edge_of_focus = c.center_at(0.0) + c.focus_w / 2.0;
        let left_edge_of_next = c.center_at(1.0) - c.tile_w / 2.0;
        assert!((left_edge_of_next - right_edge_of_focus - c.gap).abs() < 1e-3);
        let left_edge_of_focus = c.center_at(0.0) - c.focus_w / 2.0;
        let right_edge_of_prev = c.center_at(-1.0) + c.tile_w / 2.0;
        assert!((left_edge_of_focus - right_edge_of_prev - c.gap).abs() < 1e-3);
        assert!(c.focus_w > c.tile_w && c.focus_h > c.tile_h);
        // A tile between places is between sizes.
        assert!(c.width_at(0.5) < c.focus_w && c.width_at(0.5) > c.tile_w);
    }

    #[test]
    fn the_carousel_fills_from_the_edges_and_centres_in_between() {
        let m = Metrics::new(90.0, 56.25);
        let c = m.carousel();
        let (w, g, n) = (m.width, m.gutter, 9);
        // The first tile starts at the gutter, not in the middle.
        let at = c.anchor(0.0, n, w, g);
        assert!((at - c.focus_w / 2.0 - g).abs() < 1e-3);
        // Mid-way the focus is centred.
        assert!((c.anchor(4.0, n, w, g) - w / 2.0).abs() < 1e-3);
        // The last tile ends at the other gutter.
        let last = c.anchor(8.0, n, w, g);
        assert!((last + c.focus_w / 2.0 - (w - g)).abs() < 1e-3);
        // Between places the anchor moves smoothly.
        assert!(c.anchor(0.5, n, w, g) <= w / 2.0 && c.anchor(0.5, n, w, g) >= at);
        // A few tiles that fit start at the left edge.
        assert_eq!(c.anchor(0.0, 2, w, g), at);
    }

    #[test]
    fn every_layout_fits_at_every_interface_size() {
        for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0), (3840.0, 2160.0)] {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                let rem = 16.0 * scale;
                let m = Metrics::new(w / rem, h / rem);
                let car = m.carousel();
                assert!(
                    car.header + car.focus_h + car.dots + car.info <= m.area() + 0.01
                        || car.focus_h <= 9.0 + 0.01,
                    "{w}×{h} at {scale}"
                );
                let grid = m.system_grid();
                assert!(grid.cols >= 2 && grid.rows_shown >= 1);
                let used =
                    grid.cols as f32 * (grid.tile * GRID_FOCUS_SCALE + TILE_GAP) - TILE_GAP + RAIL;
                assert!(
                    used <= m.width - 2.0 * m.gutter + 0.01,
                    "{w}×{h} at {scale}"
                );
                let list = m.system_list();
                assert!(
                    list.rows_shown >= 1 && list.panel_w > 10.0,
                    "{w}×{h} at {scale}"
                );
                let spot = m.system_spotlight();
                assert!(spot.hero > 0.0, "{w}×{h} at {scale}");
            }
        }
    }
}
