//! Sortable, selectable Material 3 DataTable section for the desktop showcase.

use surface_app::View;
use weave_desktop::{Action, action};
use weave_reactive::{ReadSignal, WriteSignal, signal};
use weave_surface::desktop::{
    DataTableAlign, DataTableColumn, DataTableOptions, DataTableRow, DataTableSort, DesktopTheme,
};

#[derive(Clone)]
struct TaskItem {
    id: &'static str,
    name: &'static str,
    owner: &'static str,
    latency_ms: u32,
    latency_label: &'static str,
    selected: bool,
}

#[derive(Clone, Copy)]
pub struct TableState {
    rows: (ReadSignal<Vec<TaskItem>>, WriteSignal<Vec<TaskItem>>),
    sort: (ReadSignal<DataTableSort>, WriteSignal<DataTableSort>),
}

impl TableState {
    pub fn new() -> Self {
        let initial = vec![
            TaskItem {
                id: "task-1",
                name: "Sync Material tokens",
                owner: "surface",
                latency_ms: 14,
                latency_label: "14 ms",
                selected: true,
            },
            TaskItem {
                id: "task-2",
                name: "Verify viewport flip",
                owner: "weave",
                latency_ms: 8,
                latency_label: "8 ms",
                selected: false,
            },
            TaskItem {
                id: "task-3",
                name: "Bundle Hangar app",
                owner: "hangar",
                latency_ms: 42,
                latency_label: "42 ms",
                selected: false,
            },
        ];
        Self {
            rows: signal(initial),
            sort: signal(DataTableSort::None),
        }
    }

    pub fn view(&self, theme: &DesktopTheme) -> View<Action> {
        let sort_dir = self.sort.0.get();
        let set_sort = self.sort.1;
        let toggle_sort = action(move || {
            set_sort.update(|s| {
                *s = match *s {
                    DataTableSort::None | DataTableSort::Descending => DataTableSort::Ascending,
                    DataTableSort::Ascending => DataTableSort::Descending,
                };
            });
        });

        let mut items = self.rows.0.get();
        match sort_dir {
            DataTableSort::Ascending => items.sort_by_key(|row| row.latency_ms),
            DataTableSort::Descending => {
                items.sort_by_key(|row| std::cmp::Reverse(row.latency_ms));
            }
            DataTableSort::None => {}
        }

        let set_rows = self.rows.1;
        let all_selected = items.iter().all(|row| row.selected);
        let select_all = action(move || {
            set_rows.update(|list| {
                let target = !all_selected;
                for row in list {
                    row.selected = target;
                }
            });
        });

        let columns = [
            DataTableColumn::new("col-task", "Task"),
            DataTableColumn::new("col-owner", "Crate").with_width(110.),
            DataTableColumn::new("col-latency", "Latency")
                .with_align(DataTableAlign::End)
                .with_width(110.)
                .with_sort(sort_dir)
                .with_on_sort(toggle_sort),
        ];

        let table_rows: Vec<DataTableRow<'_, Action>> = items
            .iter()
            .map(|row| {
                let row_id = row.id;
                let toggle = action(move || {
                    set_rows.update(|list| {
                        if let Some(target) = list.iter_mut().find(|item| item.id == row_id) {
                            target.selected = !target.selected;
                        }
                    });
                });
                DataTableRow::new(row.id, [row.name, row.owner, row.latency_label])
                    .with_selected(row.selected)
                    .with_on_select(toggle)
            })
            .collect();

        theme.data_table(
            DataTableOptions::new("tasks-table", "Workspace tasks")
                .with_selectable(true)
                .with_on_select_all(select_all),
            columns,
            table_rows,
        )
    }
}
