// Imports
use crate::store::chrono_comp::StrokeLayer;
use rand::{RngExt, SeedableRng};
use rnote_compose::Style;
use rnote_compose::builders::PenPathBuilderType;
use rnote_compose::style::PressureCurve;
use rnote_compose::style::smooth::SmoothOptions;
use rnote_compose::style::textured::TexturedOptions;
use serde::{Deserialize, Serialize};

#[derive(
    Debug,
    Copy,
    Clone,
    Eq,
    PartialEq,
    Serialize,
    Deserialize,
    num_derive::FromPrimitive,
    num_derive::ToPrimitive,
)]
#[serde(rename = "brush_style")]
pub enum BrushStyle {
    #[serde(rename = "marker")]
    Marker = 0,
    #[serde(rename = "solid")]
    Solid,
    #[serde(rename = "textured")]
    Textured,
}

impl Default for BrushStyle {
    fn default() -> Self {
        Self::Solid
    }
}

impl TryFrom<u32> for BrushStyle {
    type Error = anyhow::Error;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        num_traits::FromPrimitive::from_u32(value).ok_or_else(|| {
            anyhow::anyhow!("BrushStyle try_from::<u32>() for value {} failed", value)
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename = "marker_options")]
pub struct MarkerOptions(SmoothOptions);

impl Default for MarkerOptions {
    fn default() -> Self {
        let mut options = SmoothOptions::default();
        options.pressure_curve = PressureCurve::Const;
        options.stroke_width = 12.0;

        Self(options)
    }
}

impl std::ops::Deref for MarkerOptions {
    type Target = SmoothOptions;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for MarkerOptions {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename = "solid_options")]
pub struct SolidOptions(SmoothOptions);

impl Default for SolidOptions {
    fn default() -> Self {
        Self(SmoothOptions::default())
    }
}

impl std::ops::Deref for SolidOptions {
    type Target = SmoothOptions;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for SolidOptions {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename = "brush_config")]
pub struct BrushConfig {
    #[serde(rename = "builder_type")]
    pub builder_type: PenPathBuilderType,
    #[serde(rename = "style")]
    pub style: BrushStyle,
    #[serde(rename = "marker_options")]
    pub marker_options: MarkerOptions,
    #[serde(rename = "solid_options")]
    pub solid_options: SolidOptions,
    #[serde(rename = "textured_options")]
    pub textured_options: TexturedOptions,
    /// "Đậm": new strokes are drawn [Self::BOLD_FACTOR] times as wide, the width setting stays
    #[serde(rename = "bold")]
    pub bold: bool,
    /// "Nét thanh nét đậm": strokes going up come out thin, strokes pulled down thick (the
    /// brush sets each point's pressure from the direction the pen moves)
    #[serde(rename = "thanh_dam")]
    pub thanh_dam: bool,
}

impl BrushConfig {
    pub const STROKE_WIDTH_MIN: f64 = 0.1;
    pub const STROKE_WIDTH_MAX: f64 = 500.0;
    /// How much wider "Đậm" makes the strokes
    pub const BOLD_FACTOR: f64 = 2.0;

    /// The width strokes are drawn with: the set width, wider when bold.
    fn drawn_width(&self, width: f64) -> f64 {
        if self.bold {
            (width * Self::BOLD_FACTOR).min(Self::STROKE_WIDTH_MAX)
        } else {
            width
        }
    }

    pub(crate) fn layer_for_current_options(&self) -> StrokeLayer {
        match &self.style {
            BrushStyle::Marker => StrokeLayer::Highlighter,
            BrushStyle::Solid | BrushStyle::Textured => StrokeLayer::UserLayer(0),
        }
    }

    /// A new seed for new shapes
    pub(crate) fn new_style_seeds(&mut self) {
        let seed = Some(rand_pcg::Pcg64::from_rng(&mut rand::rng()).random());
        self.textured_options.seed = seed;
    }

    pub(crate) fn style_for_current_options(&self) -> Style {
        match &self.style {
            BrushStyle::Marker => {
                let MarkerOptions(mut options) = self.marker_options.clone();
                options.stroke_width = self.drawn_width(options.stroke_width);
                if self.thanh_dam {
                    options.pressure_curve = PressureCurve::Linear;
                }
                Style::Smooth(options)
            }
            BrushStyle::Solid => {
                let SolidOptions(mut options) = self.solid_options.clone();
                options.stroke_width = self.drawn_width(options.stroke_width);
                if self.thanh_dam {
                    options.pressure_curve = PressureCurve::Linear;
                }
                Style::Smooth(options)
            }
            BrushStyle::Textured => {
                let mut options = self.textured_options.clone();
                options.stroke_width = self.drawn_width(options.stroke_width);
                if self.thanh_dam {
                    options.pressure_curve = PressureCurve::Linear;
                }
                Style::Textured(options)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bold_doubles_the_drawn_width_only() {
        let mut config = BrushConfig::default();
        config.solid_options.stroke_width = 3.0;
        let width = |c: &BrushConfig| match c.style_for_current_options() {
            Style::Smooth(o) => o.stroke_width,
            Style::Textured(o) => o.stroke_width,
            _ => unreachable!(),
        };
        config.style = BrushStyle::Solid;
        assert_eq!(width(&config), 3.0);
        config.bold = true;
        assert_eq!(width(&config), 6.0);
        // The setting is kept, so turning bold off goes back to it
        assert_eq!(config.solid_options.stroke_width, 3.0);
        config.style = BrushStyle::Textured;
        config.textured_options.stroke_width = 400.0;
        assert_eq!(width(&config), BrushConfig::STROKE_WIDTH_MAX);
    }
}
