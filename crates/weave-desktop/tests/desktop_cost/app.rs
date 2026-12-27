//! A made-up app with the shape of Rusterm, for the benchmark and its test.
//! See `docs/operations/desktop-cost.md`.

use std::cell::{Cell as Shared, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use surface::{Align, CellGrid, Color, FontFamily, Length, Node, Role, Style, TextMeasurer};
use surface_app::{CursorStyle, Runtime, View};
use weave_desktop::{Action, Sender, WeaveApp, action};
use weave_reactive::{ReadSignal, WriteSignal, signal};

use crate::counter::{self, Cost};

pub const WORKSPACES: usize = 8;
pub const WINDOW: (f32, f32) = (1440., 900.);
/// What fits the main area of that window, with a letter of 8 by 16.
const COLUMNS: u32 = 150;
const ROWS: u32 = 46;

const TEXT: Color = Color(230, 225, 229, 255);
const DIM: Color = Color(202, 196, 208, 255);
const SURFACE: Color = Color(20, 18, 24, 255);
const RAISED: Color = Color(43, 41, 48, 255);

type V = View<Action>;

/// How the tabs are shared between the workspaces.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Placement {
    /// Between all workspaces. The row shows those of one.
    Spread,
    /// The workspace in view has all of them.
    One,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Nothing,
    HiddenTitle,
    ShownTitle,
    Grid,
}

struct Tab {
    id: usize,
    title: String,
    status: usize,
}

struct Workspace {
    name: String,
    tabs: Vec<Tab>,
}

struct Model {
    workspaces: Vec<Workspace>,
    grid: CellGrid,
}

/// What the benchmark reads about the view function alone.
#[derive(Default)]
pub struct Probe {
    /// Count the allocations of the view function, not its time.
    pub counting: Shared<bool>,
    pub time: Shared<Duration>,
    pub cost: Shared<Option<Cost>>,
    /// Reads the titles of all tabs in the state, for the last app made.
    pub titles: RefCell<Option<Titles>>,
}

type Titles = Box<dyn Fn() -> Vec<String>>;

impl Probe {
    /// The titles of all tabs, also of those that do not show, by their ID.
    #[allow(dead_code)] // The test reads them, the benchmark does not.
    pub fn titles(&self) -> Vec<String> {
        let titles = self.titles.borrow();
        titles.as_ref().expect("an app")()
    }
}

fn grid(serial: u32) -> CellGrid {
    let text = b"let window = a_longer_name -> Result<(), Error>; ";
    let cells: Vec<surface::Cell> = (0..COLUMNS * ROWS)
        .map(|at| {
            let letter = text[(at + serial) as usize % text.len()];
            surface::Cell::new(char::from(letter), TEXT, SURFACE)
        })
        .collect();
    CellGrid::new(COLUMNS, ROWS, cells).expect("a grid")
}

fn model(total: usize, placement: Placement) -> Model {
    let mut workspaces: Vec<Workspace> = (0..WORKSPACES)
        .map(|n| Workspace {
            name: format!("work-{n:02}"),
            tabs: Vec::new(),
        })
        .collect();
    for id in 0..total {
        let at = match placement {
            Placement::Spread => id % WORKSPACES,
            Placement::One => 0,
        };
        workspaces[at].tabs.push(Tab {
            id,
            title: format!("claude · task {id}"),
            status: id % 4,
        });
    }
    Model {
        workspaces,
        grid: grid(0),
    }
}

fn apply(model: &mut Model, change: Change, serial: u32, placement: Placement) {
    let title = format!("claude · step {serial}");
    match change {
        Change::Nothing => {}
        Change::HiddenTitle => {
            let tab = match placement {
                Placement::Spread => &mut model.workspaces[1].tabs[0],
                Placement::One => model.workspaces[0].tabs.last_mut().expect("tabs"),
            };
            tab.title = title;
        }
        Change::ShownTitle => model.workspaces[0].tabs[0].title = title,
        Change::Grid => model.grid = grid(serial),
    }
}

fn styled(size: f32, color: Color) -> Style {
    Style::default()
        .font_family(FontFamily::Named("Inter".to_owned()))
        .font_size(size)
        .line_height(16.)
        .foreground(color)
}

fn text(content: &str, size: f32, color: Color) -> V {
    View::new(
        Node::new(Role::Text, content)
            .text(content)
            .styled(styled(size, color)),
    )
}

fn group(style: Style, children: impl IntoIterator<Item = V>) -> V {
    View::new(Node::new(Role::Group, "").styled(style)).children(children)
}

fn row(gap: f32, children: impl IntoIterator<Item = V>) -> V {
    group(Style::row().gap(gap).align(Align::Center), children)
}

fn pad(width: f32) -> V {
    group(Style::default().width(Length::Px(width)), [])
}

fn symbol(id: String) -> V {
    let style = Style::default()
        .width(Length::Px(16.))
        .height(Length::Px(16.))
        .background(DIM);
    View::new(Node::new(Role::Group, "").id(id).styled(style))
}

fn button(id: &str, name: &str, style: Style, children: impl IntoIterator<Item = V>) -> V {
    View::new(Node::new(Role::Button, name).id(id).styled(style))
        .children(children)
        .cursor(CursorStyle::Pointer)
        .on_press(action(|| {}))
}

fn icon_button(id: &str, name: &str) -> V {
    let style = Style::row()
        .width(Length::Px(24.))
        .height(Length::Px(24.))
        .radius(12.)
        .align(Align::Center)
        .state_layer(TEXT);
    button(id, name, style, [symbol(format!("{id}-symbol"))])
}

fn count(tabs: &[Tab], status: usize) -> usize {
    tabs.iter().filter(|tab| tab.status == status).count()
}

fn title_bar(model: &Model, selected: &Workspace) -> V {
    let all = |status| {
        model
            .workspaces
            .iter()
            .map(|workspace| count(&workspace.tabs, status))
            .sum::<usize>()
    };
    let chips = ["waiting", "running", "done"]
        .into_iter()
        .enumerate()
        .map(|(status, word)| {
            let label = format!("{} {word}", all(status + 1));
            group(
                Style::row()
                    .height(Length::Px(32.))
                    .radius(16.)
                    .gap(6.)
                    .align(Align::Center)
                    .background(RAISED),
                [
                    pad(6.),
                    symbol(format!("chip-{word}")),
                    text(&label, 12., TEXT),
                    pad(6.),
                ],
            )
        });
    group(
        Style::row().height(Length::Px(44.)).align(Align::Center),
        [
            pad(16.),
            row(
                4.,
                [
                    text(&selected.name, 14., TEXT),
                    icon_button("rename", "Workspace settings"),
                    icon_button("up", "Move workspace up"),
                    icon_button("down", "Move workspace down"),
                    icon_button("close-workspace", "Close workspace"),
                ],
            ),
            group(Style::default().grow(1.), []),
            row(8., chips),
            pad(16.),
        ],
    )
}

fn workspace_row(index: usize, workspace: &Workspace, selected: bool) -> V {
    let names = group(
        Style::column().grow(1.).clip(true),
        [
            text(&workspace.name, 13., TEXT),
            text(&format!("{} sessions", workspace.tabs.len()), 11., DIM),
        ],
    );
    let counters = (0..4).filter_map(|status| {
        let count = count(&workspace.tabs, status);
        (count > 0).then(|| {
            row(
                0.,
                [
                    symbol(format!("workspace-{index}-{status}")),
                    text(&count.to_string(), 11., DIM),
                ],
            )
        })
    });
    let mut style = Style::row()
        .height(Length::Px(50.))
        .radius(25.)
        .gap(8.)
        .align(Align::Center)
        .state_layer(TEXT);
    if selected {
        style = style.background(RAISED);
    }
    button(
        &format!("workspace-{index}"),
        &workspace.name,
        style,
        [pad(8.), names, row(8., counters), pad(8.)],
    )
    .on_context_menu(|_| action(|| {}))
}

fn sidebar(model: &Model) -> V {
    let filter = View::new(
        Node::new(Role::TextInput, "Filter workspaces")
            .id("filter")
            .text("")
            .styled(styled(13., TEXT).height(Length::Px(24.)).grow(1.)),
    )
    .on_input(|_| action(|| {}));
    let rows = model
        .workspaces
        .iter()
        .enumerate()
        .map(|(index, workspace)| workspace_row(index, workspace, index == 0));
    let list = View::new(
        Node::new(Role::Group, "Workspace list")
            .id("workspace-list")
            .shrink_to_fit_height()
            .styled(Style::column().height(Length::Px(0.)).grow(1.).clip(true)),
    )
    .children([group(Style::column().gap(4.), rows)])
    .vertical_touch_scroll();
    let bottom = |id: &str, name: &str| {
        let style = Style::row()
            .height(Length::Px(36.))
            .radius(10.)
            .gap(8.)
            .align(Align::Center)
            .state_layer(TEXT);
        button(
            id,
            name,
            style,
            [
                pad(10.),
                symbol(format!("{id}-symbol")),
                text(name, 12., DIM),
            ],
        )
    };
    View::new(
        Node::new(Role::Navigation, "Workspaces")
            .id("sidebar")
            .styled(Style::column().width(Length::Px(240.)).clip(true)),
    )
    .children([
        row(
            6.,
            [
                filter,
                icon_button("sort", "Sort workspaces"),
                icon_button("new-workspace", "New workspace"),
            ],
        ),
        list,
        bottom("pipelines", "Pipelines"),
        bottom("settings", "Settings"),
    ])
}

fn tab(index: usize, tab: &Tab, selected: bool) -> V {
    let mut parts = vec![
        pad(8.),
        symbol(format!("session-{index}-status")),
        symbol(format!("session-{index}-agent")),
        text(&tab.title, 12.5, TEXT),
    ];
    let mut style = Style::row()
        .height(Length::Px(32.))
        .radius(8.)
        .gap(6.)
        .align(Align::Center)
        .state_layer(TEXT);
    if selected {
        style = style.background(RAISED);
        parts.push(icon_button(&format!("close-{index}"), "Close tab"));
    }
    parts.push(pad(8.));
    View::new(
        Node::new(Role::Tab, &tab.title)
            .id(format!("session-{}", tab.id))
            .styled(style.clip(true)),
    )
    .children(parts)
    .on_press(action(|| {}))
    .on_context_menu(|_| action(|| {}))
    .cursor(CursorStyle::Pointer)
}

fn main_area(model: &Model, selected: &Workspace) -> V {
    let tabs = selected
        .tabs
        .iter()
        .enumerate()
        .map(|(index, session)| tab(index, session, index == 0));
    let strip = View::new(
        Node::new(Role::TabList, "Sessions")
            .id("tabs")
            .shrink_to_fit_width()
            .styled(Style::row().height(Length::Px(40.)).clip(true)),
    )
    .children([group(Style::row().height(Length::Px(32.)).gap(4.), tabs)]);
    let tab_bar = group(
        Style::row()
            .height(Length::Px(40.))
            .gap(4.)
            .align(Align::Center),
        [
            strip,
            text(&selected.tabs.len().to_string(), 12., DIM),
            icon_button("new-session", "New tab"),
            icon_button("quick-open", "Quick open tab"),
        ],
    );
    let context = group(
        Style::row()
            .height(Length::Px(32.))
            .gap(8.)
            .align(Align::Center),
        [
            symbol("folder".to_owned()),
            text("~/repos/app/main", 12., DIM),
            symbol("branch".to_owned()),
            text("main", 12., DIM),
            icon_button("inspector", "Inspector"),
        ],
    );
    let terminal = View::new(
        Node::new(Role::Group, "Terminal")
            .id("terminal-grid-0")
            .cell_grid(model.grid.clone())
            .styled(Style::default().grow(1.)),
    );
    let hints = [
        ("⌘T", "New tab"),
        ("⌘← →", "Switch tab"),
        ("⌘P", "Go to tab"),
        ("⌘1-9", "Workspace"),
        ("⌘J", "Next waiting"),
        ("⌘F", "Find"),
        ("⌘I", "Inspector"),
    ]
    .map(|(keys, what)| row(6., [text(keys, 11., TEXT), text(what, 11., DIM)]));
    let shortcuts = group(
        Style::row().height(Length::Px(32.)).align(Align::Center),
        [row(16., hints)],
    );
    View::new(
        Node::new(Role::Group, "Sessions")
            .id("main")
            .shrink_to_fit_width()
            .shrink_to_fit_height()
            .styled(Style::column().grow(1.).clip(true)),
    )
    .children([tab_bar, context, terminal, shortcuts])
}

fn view(state: ReadSignal<Model>) -> V {
    state.with(|model| {
        let selected = &model.workspaces[0];
        let body = group(
            Style::row().grow(1.).clip(true),
            [sidebar(model), main_area(model, selected)],
        );
        View::new(
            Node::new(Role::Window, "app")
                .id("window")
                .styled(Style::column().clip(true).background(SURFACE)),
        )
        .children([title_bar(model, selected), body])
    })
}

/// The app, and the way to change it.
pub fn app(
    total: usize,
    placement: Placement,
    probe: &Rc<Probe>,
) -> (WeaveApp, Sender<(Change, u32)>) {
    let probe = Rc::clone(probe);
    WeaveApp::with_state(
        || {},
        move |cx| {
            let (state, set_state): (ReadSignal<Model>, WriteSignal<Model>) =
                signal(model(total, placement));
            *probe.titles.borrow_mut() = Some(Box::new(move || {
                state.with(|model| {
                    let mut tabs: Vec<&Tab> = model
                        .workspaces
                        .iter()
                        .flat_map(|workspace| &workspace.tabs)
                        .collect();
                    tabs.sort_by_key(|tab| tab.id);
                    tabs.iter().map(|tab| tab.title.clone()).collect()
                })
            }));
            let sender = cx.sender(move |(change, serial)| {
                if change != Change::Nothing {
                    set_state.update(|model| apply(model, change, serial, placement));
                }
            });
            cx.title_from(move || state.with(|model| model.workspaces[0].tabs[0].title.clone()));
            let run = move || {
                if probe.counting.get() {
                    let (cost, view) = counter::count(|| view(state));
                    probe.cost.set(Some(cost));
                    view
                } else {
                    let start = Instant::now();
                    let view = view(state);
                    probe.time.set(start.elapsed());
                    view
                }
            };
            (sender, run)
        },
    )
}

/// A letter of 8 by 16, as `weave_desktop::testing::Harness` measures.
pub struct Cell8x16;

impl TextMeasurer for Cell8x16 {
    fn measure(&mut self, text: &str, _: f32, _: Option<f32>) -> (f32, f32) {
        (text.chars().count() as f32 * 8.0, 16.0)
    }
}

/// The app in a runtime that has laid out its first view.
pub fn open(
    total: usize,
    placement: Placement,
    probe: &Rc<Probe>,
) -> (Runtime<WeaveApp>, Sender<(Change, u32)>) {
    let (app, sender) = app(total, placement, probe);
    let mut runtime = Runtime::new(app).expect("a view");
    draw(&mut runtime);
    (runtime, sender)
}

pub fn draw(runtime: &mut Runtime<WeaveApp>) {
    let frame = runtime
        .render_extended(WINDOW.0, WINDOW.1, &mut Cell8x16)
        .expect("a frame");
    std::hint::black_box(frame);
}

/// The tabs in the row, and those of them that the row does not cut off.
pub fn row_of_tabs(runtime: &Runtime<WeaveApp>) -> (usize, usize) {
    let (dom, layout) = (runtime.dom(), runtime.computed().expect("a layout"));
    let bounds = |id: &str| {
        let id = dom.by_id(id)?;
        let node = layout.nodes.iter().find(|node| node.id == id)?;
        Some(node.bounds)
    };
    let strip = bounds("tabs").expect("the row");
    let end = strip.x + strip.width;
    // No app here has more than 100 tabs.
    let tabs: Vec<_> = (0..100)
        .filter_map(|n| bounds(&format!("session-{n}")))
        .collect();
    let fit = tabs.iter().filter(|tab| tab.x + tab.width <= end).count();
    (tabs.len(), fit)
}
