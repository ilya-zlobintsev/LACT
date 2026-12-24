pub use super::detachable_page::PageEntry;
use super::{
    detachable_page::{DetachablePage, DetachablePageInit, DetachablePageMsg},
    pages::PageId,
    utils::ext::RelmLaunchable,
};
use adw::prelude::*;
use gtk::accessible;
use relm4::{ComponentController, ComponentParts, ComponentSender, binding::BoolBinding};

pub struct PageNavigation {
    pages: Vec<relm4::Controller<DetachablePage>>,
}

pub struct PageNavigationInit {
    pub pages: Vec<PageEntry>,
    pub parent: adw::ApplicationWindow,
    pub sensitive: BoolBinding,
}

#[derive(Debug)]
pub enum PageNavigationMsg {
    Select(usize),
    Show(PageId),
    SyncSelection,
    CloseWindows,
}

#[relm4::component(pub)]
impl relm4::Component for PageNavigation {
    type Init = PageNavigationInit;
    type Input = PageNavigationMsg;
    type Output = ();
    type CommandOutput = ();

    view! {
        #[root]
        gtk::ListBox {
            add_css_class: "navigation-sidebar",
            update_property: &[accessible::Property::Label("navigation-sidebar")],

            set_vexpand: true,
            connect_row_selected[sender] => move |_, row| {
                if let Some(row) = row {
                    sender.input(PageNavigationMsg::Select(row.index() as usize));
                }
            } @ selection_signal,
        },

        #[name = "stack"]
        gtk::Stack {
            set_hhomogeneous: false,
            set_vhomogeneous: false,
            connect_visible_child_name_notify => PageNavigationMsg::SyncSelection,
        },

        #[name = "header_stack"]
        gtk::Stack {
            set_hhomogeneous: false,
            set_vhomogeneous: false,
        },
    }

    fn init(
        init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let pages = init
            .pages
            .into_iter()
            .map(|page| {
                DetachablePage::detach(DetachablePageInit {
                    page,
                    parent: init.parent.clone(),
                    sensitive: init.sensitive.clone(),
                })
            })
            .collect();
        let model = Self { pages };
        let widgets = view_output!();

        for page in &model.pages {
            root.append(&page.widgets().row);
            let id = page.model().init.page.id.as_str();
            widgets
                .stack
                .add_titled(page.widget(), Some(id), &page.model().init.page.title);
            widgets
                .header_stack
                .add_named(&page.widgets().header_slot, Some(id));
        }

        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: Self::Input,
        _sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        match msg {
            PageNavigationMsg::Select(index) => {
                widgets
                    .stack
                    .set_visible_child_name(self.pages[index].model().init.page.id.as_str());
            }
            PageNavigationMsg::Show(id) => {
                if let Some(page) = self
                    .pages
                    .iter()
                    .find(|page| page.model().init.page.id == id)
                    && page.model().is_detached()
                {
                    page.emit(DetachablePageMsg::Detach);
                } else {
                    widgets.stack.set_visible_child_name(id.as_str());
                }
            }
            PageNavigationMsg::SyncSelection => {
                let visible_name = widgets.stack.visible_child_name();
                let index = self.pages.iter().position(|page| {
                    Some(page.model().init.page.id.as_str()) == visible_name.as_deref()
                });
                if let Some(name) = visible_name.as_deref().filter(|_| index.is_some()) {
                    widgets.header_stack.set_visible_child_name(name);
                    widgets.header_stack.set_visible(true);
                } else {
                    widgets.header_stack.set_visible(false);
                }
                root.block_signal(&widgets.selection_signal);
                root.select_row(
                    index
                        .and_then(|index| root.row_at_index(index as i32))
                        .as_ref(),
                );
                root.unblock_signal(&widgets.selection_signal);
            }
            PageNavigationMsg::CloseWindows => {
                for page in &self.pages {
                    page.emit(DetachablePageMsg::Attach);
                }
            }
        }
    }
}
