use super::{LocalTabView, MAX_TABS, TabCatalog, TabViewMode};
use yolo_presentation_layout::Axis;

const TAB_LIMIT: &str = "Close a tab before opening another";

#[derive(Clone)]
pub enum Placement {
    Tab,
    NamedTab(String),
    Split(Axis),
    Empty,
}

impl TabCatalog {
    pub fn reserve_shell(
        self,
        placement: Placement,
        occupied_by_creation: bool,
    ) -> anyhow::Result<Self> {
        let mut tabs = self;
        let mut layout = tabs.active().view.layout.clone();
        let panes = layout.panes();
        let empty =
            matches!(panes.as_slice(), [pane] if pane.terminal.is_none()) && !occupied_by_creation;
        match placement {
            Placement::Empty | Placement::Tab | Placement::NamedTab(_) if !empty => {
                let name = match placement {
                    Placement::NamedTab(name) => name,
                    _ => tabs.new_tab_name()?,
                };
                tabs.create(&name)?;
                layout = tabs.active().view.layout.clone();
            }
            Placement::Split(axis) if !empty => {
                layout.split(axis, None)?;
            }
            Placement::NamedTab(name) => tabs.rename(tabs.active().id, &name)?,
            _ => {}
        }
        tabs.update_active(LocalTabView {
            layout: layout.clone(),
            view: TabViewMode::Terminal,
        });
        Ok(tabs)
    }

    pub fn new_tab_name(&self) -> anyhow::Result<String> {
        anyhow::ensure!(self.count_for(self.machine()) < MAX_TABS, TAB_LIMIT);
        self.next_name(self.machine())
    }
}
