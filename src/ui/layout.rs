use gpui::{AnyElement, Div, Window, div, prelude::*, px};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeClass {
    /// Narrow or half-tiled desktop windows (< 1120px).
    Compact,
    /// Standard laptop / medium tiled windows (1120px..1520px).
    Medium,
    /// Full HD / spacious desktop windows (1520px..2040px).
    Wide,
    /// QHD / 4K / ultrawide monitors (>= 2040px).
    Ultrawide,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutMetrics {
    pub viewport_width: f32,
    pub size_class: SizeClass,
    pub sidebar_width: f32,
    pub workspace_width: f32,

    // Reader & article list
    pub article_list_title_width: f32,
    pub article_list_magazine_width: f32,
    pub reader_pad_x: f32,

    // Omafeeds Daily
    pub brief_history_width: f32,
    pub brief_wire_width: f32,
    pub brief_max_width: f32,
    pub brief_pad_x: f32,

    // Research
    pub research_projects_width: f32,
    pub research_max_width: f32,
    pub research_pad_x: f32,

    // Storylines
    pub storylines_rail_width: f32,
    pub storylines_max_width: f32,

    // Discover
    pub discover_cats_width: f32,
    pub discover_pad_x: f32,
}

impl LayoutMetrics {
    pub fn from_window(window: &Window, focus_mode: bool) -> Self {
        let width: f32 = window.viewport_size().width.into();
        Self::from_viewport(width, focus_mode)
    }

    pub fn from_viewport(viewport_width: f32, focus_mode: bool) -> Self {
        let w = viewport_width.max(640.0);
        let size_class = if w < 1120.0 {
            SizeClass::Compact
        } else if w < 1520.0 {
            SizeClass::Medium
        } else if w < 2040.0 {
            SizeClass::Wide
        } else {
            SizeClass::Ultrawide
        };

        let sidebar_width = if focus_mode {
            0.0
        } else {
            match size_class {
                SizeClass::Compact => 216.0,
                SizeClass::Medium => 244.0,
                SizeClass::Wide => 260.0,
                SizeClass::Ultrawide => 272.0,
            }
        };
        let workspace_width = (w - sidebar_width).max(360.0);

        // Article list scales gently with available workspace so neither list nor reader starves.
        let article_list_title_width = (workspace_width * 0.30).clamp(290.0, 440.0).round();
        let article_list_magazine_width = (workspace_width * 0.33).clamp(320.0, 490.0).round();
        let reader_pad_x = match size_class {
            SizeClass::Compact => 20.0,
            SizeClass::Medium => 28.0,
            SizeClass::Wide | SizeClass::Ultrawide => 36.0,
        };

        let brief_history_width = match size_class {
            SizeClass::Compact => 204.0,
            SizeClass::Medium => 228.0,
            SizeClass::Wide => 244.0,
            SizeClass::Ultrawide => 260.0,
        };
        let brief_wire_width = match size_class {
            SizeClass::Compact => 244.0,
            SizeClass::Medium => 272.0,
            SizeClass::Wide => 296.0,
            SizeClass::Ultrawide => 320.0,
        };
        let brief_max_width = match size_class {
            SizeClass::Compact | SizeClass::Medium => 1280.0,
            SizeClass::Wide => 1520.0,
            SizeClass::Ultrawide => 1760.0,
        };
        let brief_pad_x = match size_class {
            SizeClass::Compact => 16.0,
            SizeClass::Medium => 24.0,
            SizeClass::Wide | SizeClass::Ultrawide => 32.0,
        };

        let research_projects_width = match size_class {
            SizeClass::Compact => 204.0,
            SizeClass::Medium => 228.0,
            SizeClass::Wide => 248.0,
            SizeClass::Ultrawide => 264.0,
        };
        let research_max_width = match size_class {
            SizeClass::Compact | SizeClass::Medium => 1320.0,
            SizeClass::Wide => 1560.0,
            SizeClass::Ultrawide => 1800.0,
        };
        let research_pad_x = match size_class {
            SizeClass::Compact => 16.0,
            SizeClass::Medium => 24.0,
            SizeClass::Wide | SizeClass::Ultrawide => 32.0,
        };

        let storylines_rail_width = match size_class {
            SizeClass::Compact => 240.0,
            SizeClass::Medium => 280.0,
            SizeClass::Wide => 310.0,
            SizeClass::Ultrawide => 332.0,
        };
        let storylines_max_width = match size_class {
            SizeClass::Compact | SizeClass::Medium => 1160.0,
            SizeClass::Wide => 1360.0,
            SizeClass::Ultrawide => 1540.0,
        };

        let discover_cats_width = match size_class {
            SizeClass::Compact => 196.0,
            SizeClass::Medium => 224.0,
            SizeClass::Wide => 240.0,
            SizeClass::Ultrawide => 256.0,
        };
        let discover_pad_x = match size_class {
            SizeClass::Compact => 16.0,
            SizeClass::Medium => 24.0,
            SizeClass::Wide | SizeClass::Ultrawide => 28.0,
        };

        Self {
            viewport_width: w,
            size_class,
            sidebar_width,
            workspace_width,
            article_list_title_width,
            article_list_magazine_width,
            reader_pad_x,
            brief_history_width,
            brief_wire_width,
            brief_max_width,
            brief_pad_x,
            research_projects_width,
            research_max_width,
            research_pad_x,
            storylines_rail_width,
            storylines_max_width,
            discover_cats_width,
            discover_pad_x,
        }
    }

    /// Computes how many equal-width columns fit in `available_width` given `min_card_width` and `gap`.
    pub fn grid_columns(
        available_width: f32,
        min_card_width: f32,
        gap: f32,
        max_cols: usize,
    ) -> usize {
        if available_width <= 0.0 || min_card_width <= 0.0 || max_cols <= 1 {
            return 1;
        }
        let cols = ((available_width + gap) / (min_card_width + gap)).floor();
        (cols as isize).clamp(1, max_cols as isize) as usize
    }

    pub fn research_canvas_width(&self) -> f32 {
        (self.workspace_width - self.research_projects_width - self.research_pad_x * 2.0)
            .max(320.0)
            .min(self.research_max_width)
    }

    /// Two-column hero band (Summary + Watch/Workbench side-by-side) when Research has room.
    pub fn research_split_overview(&self) -> bool {
        self.research_canvas_width() >= 900.0
    }

    /// Two-column Topic Map & Connections band when Research has room beside the 520px graph.
    pub fn research_split_map(&self) -> bool {
        self.research_canvas_width() >= 940.0
    }

    /// Responsive column count for Research topic cards.
    pub fn research_topic_columns(&self) -> usize {
        Self::grid_columns(self.research_canvas_width(), 370.0, 14.0, 3)
    }

    /// Responsive column count for Research zine cards.
    pub fn research_zine_columns(&self) -> usize {
        Self::grid_columns(self.research_canvas_width() - 32.0, 220.0, 10.0, 4)
    }

    pub fn brief_content_width(&self, show_history: bool, show_wire: bool) -> f32 {
        let mut w = self.workspace_width;
        if show_history {
            w -= self.brief_history_width;
        }
        if show_wire {
            w -= self.brief_wire_width;
        }
        (w - self.brief_pad_x * 2.0)
            .max(320.0)
            .min(self.brief_max_width)
    }

    pub fn brief_lead_horizontal(&self, content_w: f32) -> bool {
        content_w >= 720.0
    }

    pub fn brief_lead_image_width(&self, content_w: f32) -> f32 {
        (content_w * 0.34).clamp(240.0, 420.0).round()
    }

    pub fn brief_story_columns(&self, content_w: f32) -> usize {
        Self::grid_columns(content_w, 300.0, 16.0, 4)
    }

    pub fn cards_columns(&self, split_with_reader: bool) -> usize {
        let avail = if split_with_reader {
            (self.workspace_width * 0.5).max(320.0) - 32.0
        } else {
            self.workspace_width - 32.0
        };
        Self::grid_columns(avail, 280.0, 16.0, 5)
    }

    pub fn storylines_canvas_width(&self) -> f32 {
        (self.workspace_width - self.storylines_rail_width - 48.0)
            .max(320.0)
            .min(self.storylines_max_width)
    }

    pub fn storylines_split_layout(&self) -> bool {
        self.storylines_canvas_width() >= 960.0
    }

    pub fn discover_canvas_width(&self) -> f32 {
        (self.workspace_width - self.discover_cats_width - self.discover_pad_x * 2.0).max(320.0)
    }

    pub fn discover_card_columns(&self, min_card_width: f32, max_cols: usize) -> usize {
        Self::grid_columns(self.discover_canvas_width(), min_card_width, 12.0, max_cols)
    }
}

/// Arranges equal-width cards into clean multi-column rows that fill the full container width.
/// If a partial final row has fewer items than `columns`, empty flex spacers keep card widths uniform.
pub fn balanced_grid(items: Vec<AnyElement>, columns: usize, gap_px: f32) -> Div {
    let cols = columns.max(1);
    let effective_cols = if items.is_empty() {
        1
    } else {
        cols.min(items.len())
    };

    let mut container = div().flex().flex_col().gap(px(gap_px)).w_full();
    let mut iter = items.into_iter();
    loop {
        let mut row_items: Vec<AnyElement> = Vec::with_capacity(effective_cols);
        for _ in 0..effective_cols {
            if let Some(item) = iter.next() {
                row_items.push(item);
            } else {
                break;
            }
        }
        if row_items.is_empty() {
            break;
        }
        let missing = effective_cols.saturating_sub(row_items.len());
        let mut row = div().flex().flex_row().gap(px(gap_px)).w_full();
        for item in row_items {
            row = row.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(item),
            );
        }
        for _ in 0..missing {
            row = row.child(div().flex_1().min_w(px(0.0)));
        }
        container = container.child(row);
    }
    container
}
