use gtk::prelude::{
    BoxExt as _, DrawingAreaExt as _, DrawingAreaExtManual as _, OrientableExt as _, WidgetExt as _,
};
use std::{cell::RefCell, rc::Rc};

use crate::app::pages::graphs_page::plot::{ColorExt as _, LegendLabel};

pub struct LegendEntry {
    pub label: Rc<RefCell<LegendLabel>>,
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

                set_draw_func[label = self.label.clone()] => move |_, cr, width, height| {
                    let label = label.borrow();
                    let (width, height) = (f64::from(width), f64::from(height));
                    cr.set_source(label.color.to_cairo_pattern()).unwrap();

                    match label.dashes {
                        Some(dashes) => cr.set_dash(dashes, 0.0),
                        None => cr.set_line_width(height),
                    }
                    cr.move_to(0.0, height / 2.0);
                    cr.line_to(width, height / 2.0);
                    cr.stroke().ok();
                },
            },

            #[name = "text"]
            gtk::Label {
                set_text: &self.label.borrow().text,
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
            label: Rc::new(RefCell::new(label)),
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
                widgets.text.set_text(&label.text);
                self.label.replace(label);
                widgets.swatch.queue_draw();
            }
        }
    }
}
