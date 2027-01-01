use gtk::prelude::{
    BoxExt as _, DrawingAreaExt as _, DrawingAreaExtManual as _, OrientableExt as _, WidgetExt as _,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

use crate::app::pages::graphs_page::plot::{ColorExt as _, LegendLabel, LegendSwatch};

pub struct LegendEntry {
    text: Arc<str>,
    swatch: Rc<Cell<LegendSwatch>>,
}

impl LegendEntry {
    pub fn matches(&self, label: &LegendLabel) -> bool {
        self.text == label.text && self.swatch.get() == label.swatch
    }
}

#[derive(Debug)]
pub enum LegendEntryMsg {
    SetLabel(LegendLabel),
}

#[relm4::factory(pub)]
impl relm4::factory::FactoryComponent for LegendEntry {
    type ParentWidget = gtk::FlowBox;
    type Init = LegendLabel;
    type Input = LegendEntryMsg;
    type Output = ();
    type CommandOutput = ();

    view! {
        gtk::Box {
            set_orientation: gtk::Orientation::Horizontal,
            set_spacing: 6,

            #[name = "swatch"]
            gtk::DrawingArea {
                set_content_width: 24,
                set_content_height: 10,
                set_valign: gtk::Align::Center,

                set_draw_func[style = self.swatch.clone()] => move |_, cr, width, height| {
                    let LegendSwatch { color, dashes } = style.get();
                    let (width, height) = (f64::from(width), f64::from(height));
                    cr.set_source(color.to_cairo_pattern()).unwrap();

                    if let Some(dashes) = dashes {
                        cr.set_dash(dashes, 0.0);
                        cr.move_to(0.0, height / 2.0);
                        cr.line_to(width, height / 2.0);
                        cr.stroke().ok();
                    } else {
                        cr.rectangle(0.0, 0.0, width, height);
                        cr.fill().ok();
                    }
                },
            },

            #[name = "text"]
            gtk::Label {
                set_text: &self.text,
                set_ellipsize: gtk::pango::EllipsizeMode::End,
                add_css_class: "caption",
            },
        }
    }

    fn init_model(
        label: Self::Init,
        _index: &Self::Index,
        _sender: relm4::FactorySender<Self>,
    ) -> Self {
        Self {
            text: label.text,
            swatch: Rc::new(Cell::new(label.swatch)),
        }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: Self::Input,
        _sender: relm4::FactorySender<Self>,
    ) {
        match msg {
            LegendEntryMsg::SetLabel(label) => {
                if label.swatch != self.swatch.get() {
                    self.swatch.set(label.swatch);
                    widgets.swatch.queue_draw();
                }
                if label.text != self.text {
                    widgets.text.set_text(&label.text);
                    self.text = label.text;
                }
            }
        }
    }
}
