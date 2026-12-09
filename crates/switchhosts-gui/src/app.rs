use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use chrono::Local;
use eframe::egui::{
    self, Align, Button, Color32, ComboBox, DragValue, Key, Layout, RichText, ScrollArea, TextEdit,
    Ui, Vec2,
};
use switchhosts_core::{
    apply_system_hosts, enabled_leaf_ids, fetch_remote_hosts, find_node, find_node_mut,
    insert_node, parent_id_of, remove_node, set_node_enabled, FolderMode, HostsNode, NodeKind,
    Storage, ThemeMode, WriteMode,
};

use crate::theme;

const DRAFT_SAVE_DELAY: Duration = Duration::from_millis(650);
const STATUS_LIFETIME: Duration = Duration::from_secs(8);

pub struct SwitchHostsApp {
    storage: Storage,
    dataset: switchhosts_core::Dataset,
    selected_id: Option<String>,
    editor_content: String,
    editor_id: Option<String>,
    editor_dirty: bool,
    editor_last_edit: Option<Instant>,
    dataset_dirty: bool,
    dataset_last_edit: Option<Instant>,
    collapsed: HashSet<String>,
    search: String,
    dialog: Dialog,
    status: StatusMessage,
    inspector_tab: InspectorTab,
    worker_tx: Sender<WorkerEvent>,
    worker_rx: Receiver<WorkerEvent>,
    refreshing: HashSet<String>,
    startup_refresh_started: bool,
    last_auto_tick: Instant,
    theme_dirty: bool,
    layout_debug_logged: bool,
    app_icon: Option<egui::TextureHandle>,
    resize_drag: Option<WindowResizeDrag>,
}

#[derive(Debug)]
enum WorkerEvent {
    RefreshFinished {
        id: String,
        url: String,
        result: Result<String, String>,
    },
}

#[derive(Debug)]
enum StatusMessage {
    Idle,
    Ok(String, Instant),
    Error(String, Instant),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InspectorTab {
    Details,
    Preview,
}

#[derive(Debug, Clone)]
enum Dialog {
    None,
    NewRemote {
        title: String,
        url: String,
        interval: u64,
    },
    NewFolder {
        title: String,
    },
    NewGroup {
        title: String,
    },
    ConfirmDelete {
        id: String,
        title: String,
    },
    Settings,
    About,
}

#[derive(Debug, Clone)]
struct TreeRow {
    id: String,
    title: String,
    depth: usize,
    on: bool,
    kind: NodeKindTag,
    has_children: bool,
    collapsed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeKindTag {
    Local,
    Remote,
    Group,
    Folder,
}

impl NodeKindTag {
    fn icon_and_color(self, palette: theme::Palette) -> (&'static str, Color32) {
        match self {
            Self::Local => (theme::icons::DESKTOP, palette.accent),
            Self::Remote => (
                theme::icons::CLOUD_ARROW_DOWN,
                Color32::from_rgb(116, 92, 220),
            ),
            Self::Group => (theme::icons::STACK, Color32::from_rgb(194, 122, 0)),
            Self::Folder => (
                theme::icons::FOLDER_SIMPLE,
                Color32::from_rgb(104, 116, 132),
            ),
        }
    }
}

enum TreeAction {
    Select(String),
    Toggle(String, bool),
    Collapse(String, bool),
    Delete(String),
}

#[derive(Clone, Copy)]
struct WindowResizeDrag {
    direction: egui::ResizeDirection,
    start_pointer: egui::Pos2,
    start_size: Vec2,
    start_outer: Option<egui::Pos2>,
}

fn modal_shell<T>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    subtitle: &str,
    icon: &str,
    width: f32,
    body: impl FnOnce(&mut Ui) -> T,
) -> (T, bool) {
    let palette = theme::Palette::current(ctx);
    let mut close_clicked = false;
    let response = egui::Modal::new(egui::Id::new(id))
        .backdrop_color(Color32::from_black_alpha(if palette.dark {
            118
        } else {
            58
        }))
        .frame(
            egui::Frame::new()
                .fill(palette.layer_strong)
                .stroke(egui::Stroke::new(1.0_f32, palette.stroke_strong))
                .corner_radius(egui::CornerRadius::same(12))
                .inner_margin(egui::Margin::same(16))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 18],
                    blur: 34,
                    spread: 2,
                    color: Color32::from_black_alpha(if palette.dark { 110 } else { 42 }),
                }),
        )
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                egui::Frame::new()
                    .fill(
                        palette
                            .accent
                            .gamma_multiply(if palette.dark { 0.16 } else { 0.1 }),
                    )
                    .corner_radius(egui::CornerRadius::same(7))
                    .inner_margin(egui::Margin::symmetric(7, 5))
                    .show(ui, |ui| {
                        ui.label(theme::icon_label(icon, 17.0, palette.accent));
                    });
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).size(18.0).color(palette.ink));
                    ui.label(RichText::new(subtitle).size(11.0).color(palette.muted));
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    if theme::icon_button(ui, palette, theme::icons::X, "关闭").clicked() {
                        close_clicked = true;
                    }
                });
            });
            ui.add_space(7.0);
            theme::separator(ui, palette);
            ui.add_space(9.0);
            body(ui)
        });
    let esc_or_backdrop = response.should_close();
    (response.inner, close_clicked || esc_or_backdrop)
}

fn setting_toggle(ui: &mut Ui, palette: theme::Palette, value: &mut bool, label: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_sized(
            [270.0, 24.0],
            egui::Label::new(RichText::new(label).size(13.0).color(palette.ink)).wrap(),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::toggle(ui, palette, *value).clicked() {
                *value = !*value;
                changed = true;
            }
        });
    });
    changed
}

impl SwitchHostsApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut status = StatusMessage::Idle;
        let storage = match Storage::open_default() {
            Ok(storage) => storage,
            Err(error) => {
                panic!("cannot initialize SwitchHosts data directory: {error}");
            }
        };
        let dataset = match storage.load_dataset() {
            Ok(dataset) => dataset,
            Err(error) => {
                status = StatusMessage::Error(format!("读取数据失败: {error}"), Instant::now());
                switchhosts_core::Dataset::starter()
            }
        };
        theme::install(&cc.egui_ctx, dataset.settings.theme);
        let app_icon =
            eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon.png"))
                .ok()
                .map(|icon| {
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [icon.width as usize, icon.height as usize],
                        &icon.rgba,
                    );
                    cc.egui_ctx.load_texture(
                        "switchhosts-app-icon",
                        image,
                        egui::TextureOptions::LINEAR,
                    )
                });
        let (worker_tx, worker_rx) = mpsc::channel();
        let mut app = Self {
            storage,
            dataset,
            selected_id: None,
            editor_content: String::new(),
            editor_id: None,
            editor_dirty: false,
            editor_last_edit: None,
            dataset_dirty: false,
            dataset_last_edit: None,
            collapsed: HashSet::new(),
            search: String::new(),
            dialog: Dialog::None,
            status,
            inspector_tab: InspectorTab::Details,
            worker_tx,
            worker_rx,
            refreshing: HashSet::new(),
            startup_refresh_started: false,
            last_auto_tick: Instant::now(),
            theme_dirty: false,
            layout_debug_logged: false,
            app_icon,
            resize_drag: None,
        };
        let first = app.first_leaf_id();
        if let Some(id) = first {
            app.select_node(&id, &cc.egui_ctx);
        }
        app
    }

    fn first_leaf_id(&self) -> Option<String> {
        self.dataset
            .all_nodes()
            .into_iter()
            .find(|node| node.is_leaf())
            .map(|node| node.id.clone())
    }

    fn selected_node(&self) -> Option<&HostsNode> {
        self.selected_id
            .as_deref()
            .and_then(|id| find_node(&self.dataset.nodes, id))
    }

    fn select_node(&mut self, id: &str, ctx: &egui::Context) {
        if self.selected_id.as_deref() == Some(id) {
            return;
        }
        self.flush_editor();
        let Some(node) = find_node(&self.dataset.nodes, id).cloned() else {
            return;
        };
        self.selected_id = Some(id.to_string());
        self.editor_id = Some(id.to_string());
        self.editor_dirty = false;
        self.editor_last_edit = None;
        self.editor_content = if node.is_leaf() {
            match self.storage.read_entry(id) {
                Ok(content) => content,
                Err(error) => {
                    self.set_error(format!("读取 {id} 失败: {error}"));
                    String::new()
                }
            }
        } else {
            match self.storage.aggregate(&self.dataset) {
                Ok(content) => {
                    if content.is_empty() {
                        "当前配置没有启用任何 Hosts 条目。".to_string()
                    } else {
                        content
                    }
                }
                Err(error) => format!("无法生成预览: {error}"),
            }
        };
        ctx.request_repaint();
    }

    fn set_ok(&mut self, message: impl Into<String>) {
        self.status = StatusMessage::Ok(message.into(), Instant::now());
    }

    fn set_error(&mut self, message: impl Into<String>) {
        self.status = StatusMessage::Error(message.into(), Instant::now());
    }

    fn status_message(&self) -> Option<(&str, bool)> {
        match &self.status {
            StatusMessage::Idle => None,
            StatusMessage::Ok(message, _) => Some((message, true)),
            StatusMessage::Error(message, _) => Some((message, false)),
        }
    }

    fn status_expired(&self) -> bool {
        match &self.status {
            StatusMessage::Idle => false,
            StatusMessage::Ok(_, at) | StatusMessage::Error(_, at) => {
                at.elapsed() > STATUS_LIFETIME
            }
        }
    }

    fn mark_dataset_dirty(&mut self) {
        self.dataset_dirty = true;
        self.dataset_last_edit = Some(Instant::now());
    }

    fn flush_editor(&mut self) {
        if !self.editor_dirty {
            return;
        }
        let Some(id) = self.editor_id.clone() else {
            return;
        };
        let Some(node) = find_node(&self.dataset.nodes, &id) else {
            return;
        };
        if !node.is_leaf() {
            self.editor_dirty = false;
            return;
        }
        match self.storage.write_entry(&id, &self.editor_content) {
            Ok(()) => {
                self.editor_dirty = false;
                self.editor_last_edit = None;
            }
            Err(error) => self.set_error(format!("保存草稿失败: {error}")),
        }
    }

    fn flush_dataset(&mut self) {
        if !self.dataset_dirty {
            return;
        }
        match self.storage.save_dataset(&self.dataset) {
            Ok(()) => {
                self.dataset_dirty = false;
                self.dataset_last_edit = None;
            }
            Err(error) => self.set_error(format!("保存配置失败: {error}")),
        }
    }

    fn flush_all(&mut self) {
        self.flush_editor();
        self.flush_dataset();
    }

    fn apply(&mut self) {
        self.flush_all();
        match self.storage.aggregate(&self.dataset) {
            Ok(content) => {
                match apply_system_hosts(
                    &content,
                    self.dataset.settings.write_mode,
                    Some(&self.storage.paths.history_dir),
                    self.dataset.settings.history_limit,
                ) {
                    Ok(outcome) if !outcome.changed => {
                        self.set_ok("系统 hosts 已是最新状态");
                    }
                    Ok(outcome) => {
                        let message = if outcome.elevated {
                            "系统 hosts 已更新（管理员授权）"
                        } else {
                            "系统 hosts 已更新"
                        };
                        match outcome.history_warning {
                            Some(warning) => {
                                self.set_error(format!("{message}；历史快照保存失败: {warning}"))
                            }
                            None => self.set_ok(message),
                        }
                    }
                    Err(error) => self.set_error(format!("应用失败: {error}")),
                }
            }
            Err(error) => self.set_error(format!("聚合失败: {error}")),
        }
    }

    fn toggle_node(&mut self, id: &str, enabled: bool) {
        match set_node_enabled(
            &mut self.dataset.nodes,
            id,
            enabled,
            self.dataset.settings.single_choice,
        ) {
            Ok(()) => {
                self.mark_dataset_dirty();
                self.flush_dataset();
            }
            Err(error) => self.set_error(error.to_string()),
        }
    }

    fn refresh_node(&mut self, id: &str) {
        if self.refreshing.contains(id) {
            return;
        }
        let Some(node) = find_node(&self.dataset.nodes, id) else {
            return;
        };
        let Some(url) = node.remote_url().map(str::to_owned) else {
            return;
        };
        if url.trim().is_empty() {
            self.set_error("远程节点还没有填写 URL");
            return;
        }
        self.refreshing.insert(id.to_string());
        let id = id.to_string();
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            let result = fetch_remote_hosts(&url).map_err(|error| error.to_string());
            let _ = tx.send(WorkerEvent::RefreshFinished { id, url, result });
        });
        self.set_ok("正在刷新远程 Hosts…");
    }

    fn refresh_all(&mut self) {
        let ids = self
            .dataset
            .all_nodes()
            .into_iter()
            .filter(|node| node.remote_url().is_some())
            .map(|node| node.id.clone())
            .collect::<Vec<_>>();
        if ids.is_empty() {
            self.set_ok("没有远程 Hosts 条目");
            return;
        }
        for id in ids {
            self.refresh_node(&id);
        }
    }

    fn poll_worker(&mut self) {
        let mut completed = Vec::new();
        while let Ok(event) = self.worker_rx.try_recv() {
            completed.push(event);
        }
        for WorkerEvent::RefreshFinished { id, url, result } in completed {
            self.refreshing.remove(&id);
            let current_url = find_node(&self.dataset.nodes, &id)
                .and_then(HostsNode::remote_url)
                .map(str::to_owned);
            if current_url.as_deref() != Some(url.as_str()) {
                continue;
            }
            match result {
                Ok(content) => {
                    if let Err(error) = self.storage.write_entry(&id, &content) {
                        self.set_error(format!("保存远程内容失败: {error}"));
                        continue;
                    }
                    let now = Local::now();
                    if let Some(node) = find_node_mut(&mut self.dataset.nodes, &id) {
                        node.update_remote_success(
                            &now.format("%Y-%m-%d %H:%M:%S").to_string(),
                            now.timestamp_millis(),
                        );
                    }
                    self.mark_dataset_dirty();
                    self.flush_dataset();
                    if self.selected_id.as_deref() == Some(id.as_str())
                        && self.editor_id.as_deref() == Some(id.as_str())
                        && !self.editor_dirty
                    {
                        self.editor_content = content;
                        self.editor_dirty = false;
                    }
                    let selected = enabled_leaf_ids(&self.dataset.nodes)
                        .into_iter()
                        .any(|selected| selected == id);
                    if selected
                        && self.dataset.settings.apply_after_remote_refresh
                        && !self.editor_dirty
                    {
                        self.apply();
                    } else if self.editor_dirty {
                        self.set_ok("远程 Hosts 已刷新；当前编辑草稿仍保留");
                    } else {
                        self.set_ok("远程 Hosts 已刷新");
                    }
                }
                Err(error) => {
                    if let Some(node) = find_node_mut(&mut self.dataset.nodes, &id) {
                        node.update_remote_error(&error);
                    }
                    self.mark_dataset_dirty();
                    self.flush_dataset();
                    self.set_error(format!("远程刷新失败: {error}"));
                }
            }
        }
    }

    fn auto_refresh(&mut self) {
        if !self.startup_refresh_started {
            self.startup_refresh_started = true;
            if self.dataset.settings.refresh_remote_on_start {
                for id in self
                    .dataset
                    .all_nodes()
                    .into_iter()
                    .filter(|node| node.remote_url().is_some())
                    .map(|node| node.id.clone())
                    .collect::<Vec<_>>()
                {
                    self.refresh_node(&id);
                }
            }
        }
        if self.last_auto_tick.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_auto_tick = Instant::now();
        let now_ms = Local::now().timestamp_millis();
        let due = self
            .dataset
            .all_nodes()
            .into_iter()
            .filter(|node| node.remote_url().is_some())
            .filter_map(|node| {
                let interval = node.refresh_interval().unwrap_or(0);
                if interval == 0 {
                    return None;
                }
                let due_at = node
                    .last_refresh_ms()
                    .unwrap_or(0)
                    .saturating_add((interval as i64).saturating_mul(1000));
                (now_ms >= due_at).then(|| node.id.clone())
            })
            .collect::<Vec<_>>();
        for id in due {
            self.refresh_node(&id);
        }
    }

    fn select_after_mutation(&mut self, ctx: &egui::Context, preferred: Option<String>) {
        let next = preferred
            .filter(|id| find_node(&self.dataset.nodes, id).is_some())
            .or_else(|| self.first_leaf_id());
        self.selected_id = None;
        if let Some(id) = next {
            self.select_node(&id, ctx);
        } else {
            self.editor_content.clear();
            self.editor_id = None;
        }
    }

    fn create_leaf(&mut self, ctx: &egui::Context, node: HostsNode, content: &str) {
        let parent = self.insertion_parent();
        let id = node.id.clone();
        let is_leaf = node.is_leaf();
        insert_node(&mut self.dataset.nodes, node, parent.as_deref());
        if is_leaf {
            if let Err(error) = self.storage.write_entry(&id, content) {
                self.set_error(format!("创建条目失败: {error}"));
                return;
            }
        }
        self.mark_dataset_dirty();
        self.flush_dataset();
        self.selected_id = None;
        self.select_node(&id, ctx);
    }

    fn insertion_parent(&self) -> Option<String> {
        let selected = self.selected_node()?;
        if matches!(selected.kind, NodeKind::Folder { .. }) {
            Some(selected.id.clone())
        } else {
            parent_id_of(&self.dataset.nodes, &selected.id)
        }
    }

    fn delete_node(&mut self, ctx: &egui::Context, id: &str) {
        let leaf_ids = find_node(&self.dataset.nodes, id)
            .map(subtree_leaf_ids)
            .unwrap_or_default();
        let removed = remove_node(&mut self.dataset.nodes, id);
        if removed.is_some() {
            for leaf_id in leaf_ids {
                if let Err(error) = self.storage.delete_entry(&leaf_id) {
                    self.set_error(format!("删除内容文件失败: {error}"));
                }
            }
            self.mark_dataset_dirty();
            self.flush_dataset();
            let selected_removed = self
                .selected_id
                .as_deref()
                .and_then(|selected| find_node(&self.dataset.nodes, selected))
                .is_none();
            if selected_removed {
                self.select_after_mutation(ctx, None);
            }
            self.set_ok("已删除");
        }
    }

    fn duplicate_node(&mut self, ctx: &egui::Context, id: &str) {
        let Some(source) = find_node(&self.dataset.nodes, id).cloned() else {
            return;
        };
        let mut copy = match duplicate_subtree(&self.storage, source) {
            Ok(copy) => copy,
            Err(error) => {
                self.set_error(format!("复制内容失败: {error}"));
                return;
            }
        };
        copy.title = format!("{} 副本", copy.title);
        copy.on = false;
        let new_id = copy.id.clone();
        let parent = self.insertion_parent();
        insert_node(&mut self.dataset.nodes, copy, parent.as_deref());
        self.mark_dataset_dirty();
        self.flush_dataset();
        self.selected_id = None;
        self.select_node(&new_id, ctx);
        self.set_ok("已创建副本");
    }

    fn import(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("导入 SwitchHosts 备份")
            .add_filter("JSON 备份", &["json"])
            .pick_file()
        else {
            return;
        };
        self.flush_all();
        match self.storage.import(&path) {
            Ok(dataset) => {
                self.dataset = dataset;
                self.collapsed.clear();
                self.select_after_mutation(ctx, None);
                self.set_ok("导入完成；导入前数据已自动备份");
            }
            Err(error) => self.set_error(format!("导入失败: {error}")),
        }
    }

    fn export(&mut self) {
        self.flush_all();
        let default_name = format!(
            "switchhosts-backup-{}.json",
            Local::now().format("%Y%m%d-%H%M%S")
        );
        let Some(path) = rfd::FileDialog::new()
            .set_title("导出 SwitchHosts 备份")
            .set_file_name(default_name)
            .add_filter("JSON 备份", &["json"])
            .save_file()
        else {
            return;
        };
        match self.storage.export(&self.dataset, &path) {
            Ok(()) => self.set_ok(format!("已导出到 {}", path.display())),
            Err(error) => self.set_error(format!("导出失败: {error}")),
        }
    }

    fn window_titlebar(&mut self, ctx: &egui::Context) {
        let palette = theme::Palette::current(ctx);
        egui::TopBottomPanel::top("window_titlebar")
            .exact_height(44.0)
            .frame(
                egui::Frame::new()
                    .fill(palette.titlebar)
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ctx, |ui| {
                let drag_rect = ui.max_rect();
                let drag_response = ui.interact(
                    drag_rect,
                    egui::Id::new("window_titlebar_drag"),
                    egui::Sense::click_and_drag(),
                );
                if drag_response.double_clicked() {
                    let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                } else if drag_response.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }

                ui.horizontal_centered(|ui| {
                    if let Some(icon) = &self.app_icon {
                        ui.add(
                            egui::Image::new((icon.id(), egui::vec2(20.0, 20.0)))
                                .corner_radius(4.0),
                        );
                    } else {
                        ui.label(theme::icon_label(
                            theme::icons::GLOBE_SIMPLE,
                            17.0,
                            palette.accent,
                        ));
                    }
                    ui.label(
                        RichText::new("RsHosts")
                            .size(15.0)
                            .strong()
                            .color(palette.ink),
                    );

                    let controls_width = 138.0;
                    let search_width = (ui.available_width() * 0.34)
                        .clamp(180.0, 420.0)
                        .min((ui.available_width() - controls_width - 40.0).max(150.0));
                    let side =
                        ((ui.available_width() - controls_width - search_width) * 0.5).max(8.0);
                    ui.add_space(side);
                    egui::Frame::new()
                        .fill(palette.control)
                        .stroke(egui::Stroke::new(1.0_f32, palette.stroke_strong))
                        .corner_radius(egui::CornerRadius::same(15))
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.set_width(search_width);
                            ui.horizontal_centered(|ui| {
                                ui.label(theme::icon_label(
                                    theme::icons::MAGNIFYING_GLASS,
                                    13.0,
                                    palette.faint,
                                ));
                                let response = ui.add(
                                    TextEdit::singleline(&mut self.search)
                                        .frame(false)
                                        .hint_text("搜索配置…")
                                        .desired_width(ui.available_width() - 6.0),
                                );
                                if !self.search.is_empty()
                                    && theme::icon_button(ui, palette, theme::icons::X, "清除搜索")
                                        .clicked()
                                {
                                    self.search.clear();
                                }
                                response
                            });
                        });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::window_button(ui, palette, theme::icons::X, "关闭", true)
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        let maximized =
                            ctx.input(|input| input.viewport().maximized.unwrap_or(false));
                        if theme::window_button(
                            ui,
                            palette,
                            if maximized {
                                theme::icons::COPY_SIMPLE
                            } else {
                                theme::icons::SQUARE
                            },
                            if maximized { "还原" } else { "最大化" },
                            false,
                        )
                        .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                        }
                        if theme::window_button(ui, palette, theme::icons::MINUS, "最小化", false)
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                    });
                });
            });
    }

    fn toolbar(&mut self, ctx: &egui::Context) {
        let palette = theme::Palette::current(ctx);
        egui::TopBottomPanel::top("main_toolbar")
            .exact_height(58.0)
            .frame(
                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(egui::Margin::symmetric(16, 9)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Hosts 配置").size(17.5).color(palette.ink));
                        ui.label(
                            RichText::new(format!(
                                "{} 个配置 · {} 个已启用",
                                self.dataset.all_nodes().len(),
                                enabled_leaf_ids(&self.dataset.nodes).len()
                            ))
                            .size(11.0)
                            .color(palette.muted),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::primary_button(ui, palette, theme::icons::CHECK, "应用").clicked()
                        {
                            self.apply();
                        }
                        if theme::icon_button(ui, palette, theme::icons::GEAR_SIX, "设置").clicked()
                        {
                            self.dialog = Dialog::Settings;
                        }
                        if theme::secondary_button(ui, palette, theme::icons::UPLOAD_SIMPLE, "导出")
                            .clicked()
                        {
                            self.export();
                        }
                        if theme::secondary_button(
                            ui,
                            palette,
                            theme::icons::DOWNLOAD_SIMPLE,
                            "导入",
                        )
                        .clicked()
                        {
                            self.import(ctx);
                        }
                        if theme::secondary_button(
                            ui,
                            palette,
                            theme::icons::ARROW_CLOCKWISE,
                            "刷新",
                        )
                        .clicked()
                        {
                            self.refresh_all();
                        }
                        ui.menu_button(
                            RichText::new(format!("{}  新建", theme::icons::PLUS))
                                .color(palette.ink),
                            |ui| {
                                ui.set_min_width(170.0);
                                if ui
                                    .button(format!("{}  本地 Hosts", theme::icons::DESKTOP))
                                    .clicked()
                                {
                                    self.create_leaf(
                                        ctx,
                                        HostsNode::local("新建本地 Hosts", false),
                                        "# 本地 Hosts\n",
                                    );
                                    ui.close_menu();
                                }
                                if ui
                                    .button(format!(
                                        "{}  远程 Hosts",
                                        theme::icons::CLOUD_ARROW_DOWN
                                    ))
                                    .clicked()
                                {
                                    self.dialog = Dialog::NewRemote {
                                        title: "新建远程 Hosts".into(),
                                        url: "https://".into(),
                                        interval: 0,
                                    };
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui
                                    .button(format!("{}  文件夹", theme::icons::FOLDER_PLUS))
                                    .clicked()
                                {
                                    self.dialog = Dialog::NewFolder {
                                        title: "新建文件夹".into(),
                                    };
                                    ui.close_menu();
                                }
                                if ui
                                    .button(format!("{}  组合", theme::icons::STACK_PLUS))
                                    .clicked()
                                {
                                    self.dialog = Dialog::NewGroup {
                                        title: "新建组合".into(),
                                    };
                                    ui.close_menu();
                                }
                            },
                        );
                    });
                });
            });
    }

    fn resize_edges(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        let (pointer, pressed, down) = ctx.input(|input| {
            (
                input.pointer.interact_pos(),
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
            )
        });

        if !down {
            self.resize_drag = None;
            return;
        }

        if self.resize_drag.is_none() && pressed {
            let Some(pointer) = pointer else {
                return;
            };
            let edge = 7.0;
            let corner = 16.0;
            let west = pointer.x <= screen.left() + edge;
            let east = pointer.x >= screen.right() - edge;
            let north = pointer.y <= screen.top() + edge;
            let south = pointer.y >= screen.bottom() - edge;
            let direction = match (west, east, north, south) {
                (true, false, true, false) => Some(egui::ResizeDirection::NorthWest),
                (false, true, true, false) => Some(egui::ResizeDirection::NorthEast),
                (true, false, false, true) => Some(egui::ResizeDirection::SouthWest),
                (false, true, false, true) => Some(egui::ResizeDirection::SouthEast),
                (true, false, false, false) => Some(egui::ResizeDirection::West),
                (false, true, false, false) => Some(egui::ResizeDirection::East),
                (false, false, true, false) => Some(egui::ResizeDirection::North),
                (false, false, false, true) => Some(egui::ResizeDirection::South),
                _ if pointer.x <= screen.left() + corner && pointer.y <= screen.top() + corner => {
                    Some(egui::ResizeDirection::NorthWest)
                }
                _ if pointer.x >= screen.right() - corner && pointer.y <= screen.top() + corner => {
                    Some(egui::ResizeDirection::NorthEast)
                }
                _ if pointer.x <= screen.left() + corner
                    && pointer.y >= screen.bottom() - corner =>
                {
                    Some(egui::ResizeDirection::SouthWest)
                }
                _ if pointer.x >= screen.right() - corner
                    && pointer.y >= screen.bottom() - corner =>
                {
                    Some(egui::ResizeDirection::SouthEast)
                }
                _ => None,
            };
            if let Some(direction) = direction {
                let start_outer = ctx
                    .input(|input| input.viewport().outer_rect)
                    .map(|rect| rect.min);
                self.resize_drag = Some(WindowResizeDrag {
                    direction,
                    start_pointer: pointer,
                    start_size: screen.size(),
                    start_outer,
                });
            }
        }

        let Some(resize) = self.resize_drag else {
            return;
        };
        let Some(pointer) = pointer else {
            return;
        };
        let delta = pointer - resize.start_pointer;
        let mut size = resize.start_size;
        let mut position = resize.start_outer;
        let east = matches!(
            resize.direction,
            egui::ResizeDirection::East
                | egui::ResizeDirection::NorthEast
                | egui::ResizeDirection::SouthEast
        );
        let west = matches!(
            resize.direction,
            egui::ResizeDirection::West
                | egui::ResizeDirection::NorthWest
                | egui::ResizeDirection::SouthWest
        );
        let north = matches!(
            resize.direction,
            egui::ResizeDirection::North
                | egui::ResizeDirection::NorthEast
                | egui::ResizeDirection::NorthWest
        );
        let south = matches!(
            resize.direction,
            egui::ResizeDirection::South
                | egui::ResizeDirection::SouthEast
                | egui::ResizeDirection::SouthWest
        );
        if east {
            size.x += delta.x;
        }
        if south {
            size.y += delta.y;
        }
        if west {
            size.x -= delta.x;
            if let Some(position) = &mut position {
                position.x += delta.x;
            }
        }
        if north {
            size.y -= delta.y;
            if let Some(position) = &mut position {
                position.y += delta.y;
            }
        }
        size.x = size.x.max(760.0);
        size.y = size.y.max(520.0);
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        if let Some(position) = position {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(position));
        }
    }

    fn left_panel(&mut self, ctx: &egui::Context) {
        let palette = theme::Palette::current(ctx);
        let compact = ctx.screen_rect().width() < 1000.0;
        egui::SidePanel::left("hosts_tree")
            .exact_width(if compact { 224.0 } else { 276.0 })
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(egui::Margin {
                        left: 12,
                        right: 6,
                        top: 8,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                theme::card_frame(palette).show(ui, |ui| {
                    ui.set_min_height((ui.available_height() - 2.0).max(220.0));
                    ui.horizontal(|ui| {
                        ui.label(theme::icon_label(theme::icons::LIST, 15.0, palette.accent));
                        ui.label(RichText::new("配置").size(14.0).color(palette.ink));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            theme::badge(
                                ui,
                                palette,
                                enabled_leaf_ids(&self.dataset.nodes).len().to_string(),
                                palette.success,
                            );
                        });
                    });
                    ui.add_space(4.0);
                    theme::separator(ui, palette);
                    ui.add_space(5.0);

                    let rows = tree_rows(&self.dataset.nodes, &self.collapsed, self.search.trim());
                    let mut action = None;
                    ScrollArea::vertical()
                        .id_salt("tree_scroll")
                        .auto_shrink([false, false])
                        .max_height((ui.available_height() - 38.0).max(120.0))
                        .show(ui, |ui| {
                            if rows.is_empty() {
                                ui.add_space(34.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(theme::icon_label(
                                        theme::icons::LIST_MAGNIFYING_GLASS,
                                        24.0,
                                        palette.faint,
                                    ));
                                    ui.add_space(5.0);
                                    ui.label(
                                        RichText::new(if self.search.is_empty() {
                                            "还没有 Hosts 配置"
                                        } else {
                                            "没有匹配项"
                                        })
                                        .small()
                                        .color(palette.muted),
                                    );
                                });
                            }

                            for row in &rows {
                                let selected = self.selected_id.as_deref() == Some(row.id.as_str());
                                let (rect, row_response) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 32.0),
                                    egui::Sense::click(),
                                );
                                let fill = if selected {
                                    palette.selection
                                } else if row_response.hovered() {
                                    palette.hover
                                } else {
                                    Color32::TRANSPARENT
                                };
                                ui.painter()
                                    .rect_filled(rect, egui::CornerRadius::same(6), fill);
                                let mut row_ui = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(rect.shrink2(egui::vec2(5.0, 3.0)))
                                        .layout(Layout::left_to_right(Align::Center)),
                                );
                                row_ui.spacing_mut().item_spacing.x = 6.0;
                                row_ui.add_space(row.depth as f32 * 14.0);
                                let arrow_clicked = if row.has_children {
                                    let arrow = if row.collapsed {
                                        theme::icons::CARET_RIGHT
                                    } else {
                                        theme::icons::CARET_DOWN
                                    };
                                    row_ui
                                        .add(
                                            Button::new(
                                                RichText::new(arrow)
                                                    .size(11.0)
                                                    .color(palette.faint),
                                            )
                                            .frame(false)
                                            .min_size(Vec2::new(16.0, 20.0)),
                                        )
                                        .clicked()
                                } else {
                                    row_ui.add_space(16.0);
                                    false
                                };
                                if arrow_clicked {
                                    action =
                                        Some(TreeAction::Collapse(row.id.clone(), !row.collapsed));
                                }

                                let (icon, color) = row.kind.icon_and_color(palette);
                                egui::Frame::new()
                                    .fill(color.gamma_multiply(if palette.dark {
                                        0.15
                                    } else {
                                        0.10
                                    }))
                                    .corner_radius(egui::CornerRadius::same(5))
                                    .inner_margin(egui::Margin::symmetric(4, 2))
                                    .show(&mut row_ui, |ui| {
                                        ui.label(theme::icon_label(icon, 12.0, color));
                                    });
                                let title = row_ui.add(
                                    egui::Label::new(
                                        RichText::new(&row.title).size(13.5).color(palette.ink),
                                    )
                                    .sense(egui::Sense::click())
                                    .truncate(),
                                );
                                if title.clicked() {
                                    action = Some(TreeAction::Select(row.id.clone()));
                                }
                                title.context_menu(|ui| {
                                    if ui.button("删除").clicked() {
                                        action = Some(TreeAction::Delete(row.id.clone()));
                                        ui.close_menu();
                                    }
                                });
                                row_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if theme::toggle(ui, palette, row.on).clicked() {
                                        action = Some(TreeAction::Toggle(row.id.clone(), !row.on));
                                    }
                                });
                                if row_response.clicked() && !selected {
                                    action = Some(TreeAction::Select(row.id.clone()));
                                }
                                row_response.context_menu(|ui| {
                                    if ui.button("删除").clicked() {
                                        action = Some(TreeAction::Delete(row.id.clone()));
                                        ui.close_menu();
                                    }
                                });
                                if selected {
                                    let bar = egui::Rect::from_min_max(
                                        rect.left_top(),
                                        egui::pos2(rect.left() + 2.0, rect.bottom()),
                                    );
                                    ui.painter().rect_filled(
                                        bar,
                                        egui::CornerRadius::same(2),
                                        palette.accent,
                                    );
                                }
                            }
                        });

                    if let Some(action) = action {
                        match action {
                            TreeAction::Select(id) => self.select_node(&id, ctx),
                            TreeAction::Toggle(id, enabled) => self.toggle_node(&id, enabled),
                            TreeAction::Collapse(id, collapse) => {
                                if collapse {
                                    self.collapsed.insert(id);
                                } else {
                                    self.collapsed.remove(&id);
                                }
                            }
                            TreeAction::Delete(id) => {
                                let title = find_node(&self.dataset.nodes, &id)
                                    .map(|node| node.title.clone())
                                    .unwrap_or_else(|| id.clone());
                                self.dialog = Dialog::ConfirmDelete { id, title };
                            }
                        }
                    }

                    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} 使用顶部「新建」添加配置",
                                theme::icons::INFO
                            ))
                            .size(10.5)
                            .color(palette.faint),
                        );
                    });
                });
            });
    }

    fn editor_panel(&mut self, ctx: &egui::Context) {
        let palette = theme::Palette::current(ctx);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(egui::Margin {
                        left: 6,
                        right: 6,
                        top: 8,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                theme::card_frame(palette).show(ui, |ui| {
                    ui.set_min_height((ui.available_height() - 2.0).max(260.0));
                    let Some(node) = self.selected_node().cloned() else {
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                RichText::new("从左侧选择一个配置，或使用顶部「新建」。")
                                    .color(palette.muted),
                            );
                        });
                        return;
                    };

                    ui.horizontal(|ui| {
                        let (icon, color) = kind_tag(&node).icon_and_color(palette);
                        egui::Frame::new()
                            .fill(color.gamma_multiply(if palette.dark { 0.15 } else { 0.10 }))
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(6, 4))
                            .show(ui, |ui| {
                                ui.label(theme::icon_label(icon, 16.0, color));
                            });
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&node.title).size(17.0).color(palette.ink));
                            if let Some(url) = node.remote_url() {
                                ui.label(RichText::new(url).size(11.0).color(palette.muted));
                            }
                        });
                        theme::badge(ui, palette, node.type_label(), color);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if node.is_leaf()
                                && theme::secondary_button(
                                    ui,
                                    palette,
                                    theme::icons::FLOPPY_DISK,
                                    if self.editor_dirty {
                                        "保存"
                                    } else {
                                        "已保存"
                                    },
                                )
                                .clicked()
                            {
                                self.flush_editor();
                                self.set_ok("草稿已保存");
                            }
                        });
                    });

                    ui.add_space(9.0);
                    theme::separator(ui, palette);
                    ui.add_space(9.0);

                    let editable = node.is_leaf();
                    let mut layouter = |ui: &Ui, text: &str, wrap_width: f32| {
                        let mut job = crate::highlight::hosts_layouter(text, ui);
                        job.wrap.max_width = wrap_width.max(120.0);
                        ui.fonts(|fonts| fonts.layout_job(job))
                    };
                    let editor_height = (ui.available_height() - 30.0).max(180.0);
                    let response = egui::Frame::new()
                        .fill(palette.editor)
                        .stroke(egui::Stroke::new(1.0_f32, palette.stroke))
                        .corner_radius(egui::CornerRadius::same(7))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_height(editor_height);
                            ScrollArea::vertical()
                                .id_salt(("editor_scroll", self.editor_id.clone()))
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let visible_rows = (editor_height / 18.0) as usize;
                                    ui.add(
                                        TextEdit::multiline(&mut self.editor_content)
                                            .code_editor()
                                            .desired_width(f32::INFINITY)
                                            .desired_rows(visible_rows.max(10))
                                            .interactive(editable)
                                            .layouter(&mut layouter),
                                    )
                                })
                                .inner
                        })
                        .inner;
                    if editable && response.changed() {
                        self.editor_dirty = true;
                        self.editor_last_edit = Some(Instant::now());
                    }

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if editable {
                            if self.editor_dirty {
                                ui.label(
                                    RichText::new(format!(
                                        "{}  待保存草稿",
                                        theme::icons::PENCIL_SIMPLE
                                    ))
                                    .size(10.5)
                                    .color(palette.warning),
                                );
                            } else {
                                ui.label(
                                    RichText::new(format!(
                                        "{}  草稿已保存",
                                        theme::icons::CHECK_CIRCLE
                                    ))
                                    .size(10.5)
                                    .color(palette.faint),
                                );
                            }
                        } else {
                            ui.label(
                                RichText::new("只读聚合预览")
                                    .size(10.5)
                                    .color(palette.faint),
                            );
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} 行",
                                    self.editor_content.lines().count()
                                ))
                                .size(10.5)
                                .color(palette.faint),
                            );
                        });
                    });
                });
            });
    }

    fn inspector(&mut self, ctx: &egui::Context) {
        let palette = theme::Palette::current(ctx);
        let compact = ctx.screen_rect().width() < 1000.0;
        egui::SidePanel::right("inspector")
            .exact_width(if compact { 232.0 } else { 286.0 })
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(egui::Margin {
                        left: 6,
                        right: 12,
                        top: 8,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                theme::card_frame(palette).show(ui, |ui| {
                    ui.set_min_height((ui.available_height() - 2.0).max(240.0));
                    ui.horizontal(|ui| {
                        let details_selected = self.inspector_tab == InspectorTab::Details;
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("{}  详情", theme::icons::SLIDERS))
                                        .color(if details_selected {
                                            palette.accent
                                        } else {
                                            palette.muted
                                        }),
                                )
                                .fill(if details_selected {
                                    palette.selection
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .stroke(egui::Stroke::NONE)
                                .corner_radius(egui::CornerRadius::same(6))
                                .min_size(Vec2::new(82.0, 29.0)),
                            )
                            .clicked()
                        {
                            self.inspector_tab = InspectorTab::Details;
                        }
                        let preview_selected = self.inspector_tab == InspectorTab::Preview;
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("{}  有效内容", theme::icons::FILE_TEXT))
                                        .color(if preview_selected {
                                            palette.accent
                                        } else {
                                            palette.muted
                                        }),
                                )
                                .fill(if preview_selected {
                                    palette.selection
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .stroke(egui::Stroke::NONE)
                                .corner_radius(egui::CornerRadius::same(6))
                                .min_size(Vec2::new(100.0, 29.0)),
                            )
                            .clicked()
                        {
                            self.inspector_tab = InspectorTab::Preview;
                        }
                    });
                    ui.add_space(5.0);
                    theme::separator(ui, palette);
                    ui.add_space(7.0);
                    match self.inspector_tab {
                        InspectorTab::Details => self.inspector_details(ui, ctx),
                        InspectorTab::Preview => self.inspector_preview(ui),
                    }
                });
            });
    }

    fn inspector_details(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let palette = theme::Palette::current(ctx);
        let Some(node) = self.selected_node().cloned() else {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(theme::icon_label(
                    theme::icons::SLIDERS,
                    24.0,
                    palette.faint,
                ));
                ui.label(RichText::new("未选择节点").color(palette.muted));
            });
            return;
        };

        let mut title = node.title.clone();
        theme::field_label(ui, palette, "名称");
        let title_changed = egui::Frame::new()
            .fill(palette.control)
            .stroke(egui::Stroke::new(1.0_f32, palette.stroke_strong))
            .corner_radius(egui::CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.add(
                    TextEdit::singleline(&mut title)
                        .frame(false)
                        .desired_width(f32::INFINITY),
                )
                .changed()
            })
            .inner;
        if title_changed {
            if let Some(current) = find_node_mut(&mut self.dataset.nodes, &node.id) {
                current.title = title;
            }
            self.mark_dataset_dirty();
        }

        ui.add_space(7.0);
        egui::Frame::new()
            .fill(palette.control_hover)
            .corner_radius(egui::CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("启用此配置").size(13.0).color(palette.ink));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::toggle(ui, palette, node.on).clicked() {
                            self.toggle_node(&node.id, !node.on);
                        }
                    });
                });
            });
        ui.add_space(7.0);
        ui.horizontal(|ui| {
            let (icon, color) = kind_tag(&node).icon_and_color(palette);
            ui.label(theme::icon_label(icon, 13.0, color));
            ui.label(RichText::new(node.type_label()).size(12.5).color(color));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(ui, palette, theme::icons::COPY, "复制节点 ID").clicked()
                {
                    ctx.copy_text(node.id.clone());
                    self.set_ok("已复制节点 ID");
                }
            });
        });
        ui.label(
            RichText::new(&node.id)
                .monospace()
                .size(10.0)
                .color(palette.faint),
        );
        ui.add_space(6.0);
        theme::separator(ui, palette);
        ui.add_space(7.0);

        match node.kind.clone() {
            NodeKind::Local => {
                egui::Frame::new()
                    .fill(palette.control_hover)
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(9))
                    .show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            ui.label(theme::icon_label(
                                theme::icons::INFO,
                                14.0,
                                palette.accent,
                            ));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(
                                        "普通本地 Hosts。编辑内容会自动保存为草稿，点击「应用」后同步到系统文件。",
                                    )
                                    .size(11.5)
                                    .color(palette.muted),
                                )
                                .wrap(),
                            );
                        });
                    });
            }
            NodeKind::Remote {
                url,
                refresh_interval,
                last_error,
                ..
            } => {
                theme::field_label(ui, palette, "远程 URL");
                let mut new_url = url;
                let url_response = egui::Frame::new()
                    .fill(palette.control)
                    .stroke(egui::Stroke::new(1.0_f32, palette.stroke_strong))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::singleline(&mut new_url)
                                .frame(false)
                                .desired_width(f32::INFINITY)
                                .hint_text("https://example.com/hosts"),
                        )
                    })
                    .inner;
                if url_response.lost_focus() {
                    if let Some(current) = find_node_mut(&mut self.dataset.nodes, &node.id) {
                        if let Some(url) = current.remote_url_mut() {
                            if *url != new_url {
                                *url = new_url;
                                self.mark_dataset_dirty();
                            }
                        }
                    }
                }
                ui.add_space(7.0);
                ui.horizontal(|ui| {
                    theme::field_label(ui, palette, "自动刷新");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut interval = refresh_interval;
                        let changed = ui
                            .add(DragValue::new(&mut interval).range(0..=86400).suffix(" 秒"))
                            .changed();
                        if changed {
                            if let Some(NodeKind::Remote {
                                refresh_interval, ..
                            }) = find_node_mut(&mut self.dataset.nodes, &node.id)
                                .map(|node| &mut node.kind)
                            {
                                *refresh_interval = interval;
                            }
                            self.mark_dataset_dirty();
                        }
                    });
                });
                ui.add_space(7.0);
                if theme::secondary_button(ui, palette, theme::icons::ARROW_CLOCKWISE, "立即刷新")
                    .clicked()
                {
                    self.refresh_node(&node.id);
                }
                if let Some(error) = last_error {
                    ui.label(RichText::new(error).small().color(palette.danger));
                }
            }
            NodeKind::Folder { folder_mode, .. } => {
                theme::field_label(ui, palette, "选择模式");
                let mut mode = folder_mode;
                ComboBox::from_id_salt(("folder_mode", node.id.clone()))
                    .selected_text(mode.label())
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for candidate in
                            [FolderMode::Inherit, FolderMode::Single, FolderMode::Multi]
                        {
                            ui.selectable_value(&mut mode, candidate, candidate.label());
                        }
                    });
                if mode != folder_mode {
                    if let Some(current) = find_node_mut(&mut self.dataset.nodes, &node.id) {
                        if let NodeKind::Folder { folder_mode, .. } = &mut current.kind {
                            *folder_mode = mode;
                        }
                    }
                    self.mark_dataset_dirty();
                }
                ui.label(
                    RichText::new("文件夹本身不能编辑；子项的开关决定实际生效内容。")
                        .size(10.5)
                        .color(palette.muted),
                );
            }
            NodeKind::Group { include } => {
                theme::field_label(ui, palette, "包含的条目");
                ui.label(
                    RichText::new("组合中的成员会按列表顺序生效，不受成员自身开关影响。")
                        .size(10.5)
                        .color(palette.muted),
                );
                ui.add_space(5.0);
                let mut include_set = include.into_iter().collect::<HashSet<_>>();
                let changed = false;
                let mut changed = changed;
                ScrollArea::vertical()
                    .id_salt(("group_members", node.id.clone()))
                    .max_height(260.0)
                    .show(ui, |ui| {
                        for leaf in self
                            .dataset
                            .all_nodes()
                            .into_iter()
                            .filter(|candidate| candidate.is_leaf())
                        {
                            let mut checked = include_set.contains(&leaf.id);
                            if ui
                                .checkbox(
                                    &mut checked,
                                    RichText::new(&leaf.title).color(palette.ink),
                                )
                                .changed()
                            {
                                changed = true;
                                if checked {
                                    include_set.insert(leaf.id.clone());
                                } else {
                                    include_set.remove(&leaf.id);
                                }
                            }
                        }
                    });
                if changed {
                    let ordered = self
                        .dataset
                        .all_nodes()
                        .into_iter()
                        .filter(|candidate| include_set.contains(&candidate.id))
                        .map(|candidate| candidate.id.clone())
                        .collect::<Vec<_>>();
                    if let Some(current) = find_node_mut(&mut self.dataset.nodes, &node.id) {
                        if let NodeKind::Group { include } = &mut current.kind {
                            *include = ordered;
                        }
                    }
                    self.mark_dataset_dirty();
                }
            }
        }

        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            ui.add_space(4.0);
            theme::separator(ui, palette);
            ui.horizontal(|ui| {
                if theme::secondary_button(ui, palette, theme::icons::COPY_SIMPLE, "创建副本")
                    .clicked()
                {
                    self.duplicate_node(ctx, &node.id);
                }
                if ui
                    .add(
                        Button::new(
                            RichText::new(format!("{}  删除", theme::icons::TRASH_SIMPLE))
                                .color(palette.danger),
                        )
                        .fill(palette.control)
                        .stroke(egui::Stroke::new(1.0_f32, palette.stroke_strong)),
                    )
                    .clicked()
                {
                    self.dialog = Dialog::ConfirmDelete {
                        id: node.id.clone(),
                        title: node.title.clone(),
                    };
                }
            });
        });
    }

    fn inspector_preview(&mut self, ui: &mut Ui) {
        let palette = theme::Palette::current(ui.ctx());
        ui.label(
            RichText::new("当前系统将应用的 Hosts 内容")
                .size(11.0)
                .color(palette.ink),
        );
        ui.add_space(5.0);
        let mut content = match self.storage.aggregate(&self.dataset) {
            Ok(content) => content,
            Err(error) => format!("无法生成预览: {error}"),
        };
        egui::Frame::new()
            .fill(palette.editor)
            .stroke(egui::Stroke::new(1.0_f32, palette.stroke))
            .corner_radius(egui::CornerRadius::same(7))
            .inner_margin(egui::Margin::same(9))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt("preview_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::multiline(&mut content)
                                .code_editor()
                                .interactive(false)
                                .desired_width(f32::INFINITY)
                                .desired_rows(30),
                        );
                    });
            });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        let palette = theme::Palette::current(ctx);
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(28.0)
            .frame(
                egui::Frame::new()
                    .fill(palette.background)
                    .inner_margin(egui::Margin::symmetric(13, 4)),
            )
            .show(ctx, |ui| {
                let top = ui.max_rect().top();
                ui.painter().hline(
                    ui.max_rect().x_range(),
                    top,
                    egui::Stroke::new(1.0_f32, palette.stroke),
                );
                ui.horizontal(|ui| {
                    if let Some((message, ok)) = self.status_message() {
                        ui.label(RichText::new(message).size(10.5).color(if ok {
                            palette.success
                        } else {
                            palette.danger
                        }));
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "{}  数据目录: {}",
                                theme::icons::FOLDER_SIMPLE,
                                self.storage.paths.root.display()
                            ))
                            .size(10.5)
                            .color(palette.faint),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}",
                                switchhosts_core::system_hosts_path().display()
                            ))
                            .size(10.5)
                            .color(palette.faint),
                        );
                    });
                });
            });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let palette = theme::Palette::current(ctx);
        let dialog = std::mem::replace(&mut self.dialog, Dialog::None);
        match dialog {
            Dialog::None => {}
            Dialog::NewRemote {
                mut title,
                mut url,
                mut interval,
            } => {
                let mut create = false;
                let mut cancel = false;
                let (_, close) = modal_shell(
                    ctx,
                    "new_remote_modal",
                    "新建远程 Hosts",
                    "订阅远程 Hosts 内容并按需自动刷新",
                    theme::icons::CLOUD_ARROW_DOWN,
                    440.0,
                    |ui| {
                        theme::field_label(ui, palette, "名称");
                        egui::Frame::new()
                            .fill(palette.control)
                            .stroke(egui::Stroke::new(1.0_f32, palette.stroke_strong))
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.add(
                                    TextEdit::singleline(&mut title)
                                        .frame(false)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                        ui.add_space(5.0);
                        theme::field_label(ui, palette, "URL");
                        egui::Frame::new()
                            .fill(palette.control)
                            .stroke(egui::Stroke::new(1.0_f32, palette.stroke_strong))
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.add(
                                    TextEdit::singleline(&mut url)
                                        .frame(false)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("https://example.com/hosts 或 file:///…"),
                                );
                            });
                        ui.add_space(5.0);
                        ui.horizontal(|ui| {
                            theme::field_label(ui, palette, "自动刷新间隔");
                            ui.add(DragValue::new(&mut interval).range(0..=86400).suffix(" 秒"));
                            if interval == 0 {
                                ui.label(RichText::new("已关闭").size(10.5).color(palette.faint));
                            }
                        });
                        ui.add_space(8.0);
                        theme::separator(ui, palette);
                        ui.add_space(8.0);
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if theme::primary_button(ui, palette, theme::icons::CHECK, "创建")
                                .clicked()
                            {
                                create = true;
                            }
                            if theme::secondary_button(ui, palette, theme::icons::X, "取消")
                                .clicked()
                            {
                                cancel = true;
                            }
                        });
                    },
                );
                if create {
                    let mut node = HostsNode::remote(title, url.clone(), false);
                    if let NodeKind::Remote {
                        refresh_interval, ..
                    } = &mut node.kind
                    {
                        *refresh_interval = interval;
                    }
                    self.create_leaf(ctx, node, "");
                    if !url.trim().is_empty() && url.trim() != "https://" {
                        if let Some(id) = self.selected_id.clone() {
                            self.refresh_node(&id);
                        }
                    }
                } else if cancel || close {
                    self.dialog = Dialog::None;
                } else {
                    self.dialog = Dialog::NewRemote {
                        title,
                        url,
                        interval,
                    };
                }
            }
            Dialog::NewFolder { mut title } => {
                let mut create = false;
                let (_, close) = modal_shell(
                    ctx,
                    "new_folder_modal",
                    "新建文件夹",
                    "将相关 Hosts 配置整理到同一分组",
                    theme::icons::FOLDER_PLUS,
                    380.0,
                    |ui| {
                        theme::field_label(ui, palette, "名称");
                        egui::Frame::new()
                            .fill(palette.control)
                            .stroke(egui::Stroke::new(1.0_f32, palette.stroke_strong))
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.add(
                                    TextEdit::singleline(&mut title)
                                        .frame(false)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                        ui.add_space(10.0);
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if theme::primary_button(ui, palette, theme::icons::CHECK, "创建")
                                .clicked()
                            {
                                create = true;
                            }
                        });
                    },
                );
                if create {
                    let node = HostsNode::folder(title, false);
                    let id = node.id.clone();
                    let parent = self.insertion_parent();
                    insert_node(&mut self.dataset.nodes, node, parent.as_deref());
                    self.mark_dataset_dirty();
                    self.flush_dataset();
                    self.selected_id = None;
                    self.select_node(&id, ctx);
                } else if close {
                    self.dialog = Dialog::None;
                } else {
                    self.dialog = Dialog::NewFolder { title };
                }
            }
            Dialog::NewGroup { mut title } => {
                let mut create = false;
                let (_, close) = modal_shell(
                    ctx,
                    "new_group_modal",
                    "新建组合",
                    "把多个 Hosts 配置按顺序组合使用",
                    theme::icons::STACK_PLUS,
                    400.0,
                    |ui| {
                        theme::field_label(ui, palette, "名称");
                        egui::Frame::new()
                            .fill(palette.control)
                            .stroke(egui::Stroke::new(1.0_f32, palette.stroke_strong))
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.add(
                                    TextEdit::singleline(&mut title)
                                        .frame(false)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                        ui.label(
                            RichText::new("创建后可在右侧详情中选择组合成员。")
                                .size(10.5)
                                .color(palette.muted),
                        );
                        ui.add_space(10.0);
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if theme::primary_button(ui, palette, theme::icons::CHECK, "创建")
                                .clicked()
                            {
                                create = true;
                            }
                        });
                    },
                );
                if create {
                    let include = self
                        .selected_node()
                        .filter(|node| node.is_leaf())
                        .map(|node| vec![node.id.clone()])
                        .unwrap_or_default();
                    let node = HostsNode::group(title, false, include);
                    let id = node.id.clone();
                    let parent = self.insertion_parent();
                    insert_node(&mut self.dataset.nodes, node, parent.as_deref());
                    self.mark_dataset_dirty();
                    self.flush_dataset();
                    self.selected_id = None;
                    self.select_node(&id, ctx);
                } else if close {
                    self.dialog = Dialog::None;
                } else {
                    self.dialog = Dialog::NewGroup { title };
                }
            }
            Dialog::ConfirmDelete { id, title } => {
                let mut delete = false;
                let mut cancel = false;
                let (_, close) = modal_shell(
                    ctx,
                    "confirm_delete_modal",
                    "确认删除",
                    "此操作将同时清理关联内容",
                    theme::icons::WARNING_CIRCLE,
                    400.0,
                    |ui| {
                        ui.label(
                            RichText::new(format!("确定删除“{title}”吗？"))
                                .size(13.0)
                                .color(palette.ink),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new("本地/远程条目的内容文件也会被删除。")
                                    .size(10.5)
                                    .color(palette.danger),
                            )
                            .wrap(),
                        );
                        ui.add_space(10.0);
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if ui
                                .add(
                                    Button::new(
                                        RichText::new(format!(
                                            "{}  删除",
                                            theme::icons::TRASH_SIMPLE
                                        ))
                                        .color(palette.on_danger),
                                    )
                                    .fill(palette.danger)
                                    .stroke(egui::Stroke::NONE)
                                    .corner_radius(egui::CornerRadius::same(6))
                                    .min_size(Vec2::new(82.0, 31.0)),
                                )
                                .clicked()
                            {
                                delete = true;
                            }
                            if theme::secondary_button(ui, palette, theme::icons::X, "取消")
                                .clicked()
                            {
                                cancel = true;
                            }
                        });
                    },
                );
                if delete {
                    self.delete_node(ctx, &id);
                } else if cancel || close {
                    self.dialog = Dialog::None;
                } else {
                    self.dialog = Dialog::ConfirmDelete { id, title };
                }
            }
            Dialog::Settings => self.settings_dialog(ctx),
            Dialog::About => self.about_dialog(ctx),
        }
    }

    fn settings_dialog(&mut self, ctx: &egui::Context) {
        let palette = theme::Palette::current(ctx);
        let mut next_dialog = Dialog::Settings;
        let (_, close) = modal_shell(
            ctx,
            "settings_modal",
            "设置",
            "外观、写入方式和远程刷新行为",
            theme::icons::GEAR_SIX,
            500.0,
            |ui| {
                ScrollArea::vertical()
                    .id_salt("settings_scroll")
                    .max_height(470.0)
                    .show(ui, |ui| {
                        egui::Grid::new("settings_grid")
                            .num_columns(2)
                            .spacing([24.0, 12.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("写入模式").color(palette.ink));
                                let old_mode = self.dataset.settings.write_mode;
                                ComboBox::from_id_salt("settings_write_mode")
                                    .selected_text(self.dataset.settings.write_mode.label())
                                    .width(150.0)
                                    .show_ui(ui, |ui| {
                                        for mode in [WriteMode::Append, WriteMode::Overwrite] {
                                            ui.selectable_value(
                                                &mut self.dataset.settings.write_mode,
                                                mode,
                                                mode.label(),
                                            );
                                        }
                                    });
                                if self.dataset.settings.write_mode != old_mode {
                                    self.mark_dataset_dirty();
                                }
                                ui.end_row();

                                ui.label(RichText::new("主题").color(palette.ink));
                                ComboBox::from_id_salt("settings_theme")
                                    .selected_text(match self.dataset.settings.theme {
                                        ThemeMode::System => "跟随系统",
                                        ThemeMode::Light => "浅色",
                                        ThemeMode::Dark => "深色",
                                    })
                                    .width(150.0)
                                    .show_ui(ui, |ui| {
                                        for (mode, label) in [
                                            (ThemeMode::System, "跟随系统"),
                                            (ThemeMode::Light, "浅色"),
                                            (ThemeMode::Dark, "深色"),
                                        ] {
                                            if ui
                                                .selectable_value(
                                                    &mut self.dataset.settings.theme,
                                                    mode,
                                                    label,
                                                )
                                                .changed()
                                            {
                                                self.theme_dirty = true;
                                            }
                                        }
                                    });
                                ui.end_row();

                                ui.label(RichText::new("全局单选择").color(palette.ink));
                                if setting_toggle(
                                    ui,
                                    palette,
                                    &mut self.dataset.settings.single_choice,
                                    "启用一个顶层配置时关闭其他配置",
                                ) {
                                    self.mark_dataset_dirty();
                                }
                                ui.end_row();

                                ui.label(RichText::new("重复记录").color(palette.ink));
                                if setting_toggle(
                                    ui,
                                    palette,
                                    &mut self.dataset.settings.remove_duplicate_records,
                                    "应用时移除重复域名记录",
                                ) {
                                    self.mark_dataset_dirty();
                                }
                                ui.end_row();

                                ui.label(RichText::new("刷新后应用").color(palette.ink));
                                if setting_toggle(
                                    ui,
                                    palette,
                                    &mut self.dataset.settings.apply_after_remote_refresh,
                                    "远程内容变化后自动同步到系统 hosts",
                                ) {
                                    self.mark_dataset_dirty();
                                }
                                ui.end_row();

                                ui.label(RichText::new("启动时刷新").color(palette.ink));
                                if setting_toggle(
                                    ui,
                                    palette,
                                    &mut self.dataset.settings.refresh_remote_on_start,
                                    "启动后刷新所有远程 Hosts",
                                ) {
                                    self.mark_dataset_dirty();
                                }
                                ui.end_row();

                                ui.label(RichText::new("历史保留").color(palette.ink));
                                if ui
                                    .add(
                                        DragValue::new(&mut self.dataset.settings.history_limit)
                                            .range(1..=500)
                                            .suffix(" 条"),
                                    )
                                    .changed()
                                {
                                    self.mark_dataset_dirty();
                                }
                                ui.end_row();
                            });
                        ui.add_space(10.0);
                        theme::separator(ui, palette);
                        ui.add_space(7.0);
                        egui::Frame::new()
                            .fill(palette.control_hover)
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::same(9))
                            .show(ui, |ui| {
                                ui.label(RichText::new("数据目录").size(11.5).color(palette.muted));
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(
                                            self.storage.paths.root.display().to_string(),
                                        )
                                        .monospace()
                                        .size(10.5)
                                        .color(palette.ink),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(
                                        "管理员授权由 Windows UAC / macOS / pkexec 完成。",
                                    )
                                    .size(10.5)
                                    .color(palette.faint),
                                );
                            });
                        ui.add_space(7.0);
                        if theme::secondary_button(ui, palette, theme::icons::INFO, "关于 RsHosts")
                            .clicked()
                        {
                            next_dialog = Dialog::About;
                        }
                    });
            },
        );
        self.dialog = if matches!(next_dialog, Dialog::About) {
            next_dialog
        } else if close {
            Dialog::None
        } else {
            Dialog::Settings
        };
    }

    fn about_dialog(&mut self, ctx: &egui::Context) {
        let palette = theme::Palette::current(ctx);
        let (_, close) = modal_shell(
            ctx,
            "about_modal",
            "关于 RsHosts",
            "简洁的原生 Hosts 配置管理工具",
            theme::icons::INFO,
            470.0,
            |ui| {
                ui.horizontal(|ui| {
                    if let Some(icon) = &self.app_icon {
                        ui.add(
                            egui::Image::new((icon.id(), egui::vec2(54.0, 54.0)))
                                .corner_radius(12.0),
                        );
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new("RsHosts").size(21.0).color(palette.ink));
                        theme::badge(
                            ui,
                            palette,
                            format!("版本 {}", env!("CARGO_PKG_VERSION")),
                            palette.accent,
                        );
                    });
                });
                ui.add_space(8.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "一个使用纯 Rust 与 egui 构建的 Hosts 管理工具，界面和交互参考 oldj/SwitchHosts。",
                        )
                        .size(13.0)
                        .color(palette.ink),
                    )
                    .wrap(),
                );
                ui.add_space(7.0);
                egui::Frame::new()
                    .fill(palette.control_hover)
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(9))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "原项目采用 Apache-2.0 许可证。RsHosts 保留相同许可证与署名，但与上游项目不存在官方隶属关系。",
                                )
                                .size(11.5)
                                .color(palette.muted),
                            )
                            .wrap(),
                        );
                        ui.add_space(3.0);
                        ui.hyperlink_to(
                            format!(
                                "{}  本项目地址：github.com/zhyaqi/rshosts",
                                theme::icons::GITHUB_LOGO
                            ),
                            "https://github.com/zhyaqi/rshosts",
                        );
                        ui.hyperlink_to(
                            format!("{}  上游项目：oldj/SwitchHosts", theme::icons::ARROW_UP_RIGHT),
                            "https://github.com/oldj/SwitchHosts",
                        );
                    });
            },
        );
        self.dialog = if close { Dialog::None } else { Dialog::About };
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.modifiers.command && input.key_pressed(Key::S)) {
            self.flush_editor();
            self.flush_dataset();
            self.set_ok("已保存");
        }
        if ctx.input(|input| input.modifiers.command && input.key_pressed(Key::Enter)) {
            self.apply();
        }
    }
}

impl eframe::App for SwitchHostsApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.layout_debug_logged && std::env::var_os("SWH_DEBUG_LAYOUT").is_some() {
            self.layout_debug_logged = true;
            let viewport = ctx.input(|input| input.viewport().clone());
            eprintln!(
                "layout: screen_rect={:?} ppp={} inner_rect={:?} outer_rect={:?} monitor_size={:?}",
                ctx.screen_rect(),
                ctx.pixels_per_point(),
                viewport.inner_rect,
                viewport.outer_rect,
                viewport.monitor_size
            );
        }
        self.shortcuts(ctx);
        self.poll_worker();
        self.auto_refresh();

        if self.editor_dirty
            && self
                .editor_last_edit
                .is_some_and(|instant| instant.elapsed() >= DRAFT_SAVE_DELAY)
        {
            self.flush_editor();
        }
        if self.dataset_dirty
            && self
                .dataset_last_edit
                .is_some_and(|instant| instant.elapsed() >= DRAFT_SAVE_DELAY)
        {
            self.flush_dataset();
        }
        if self.status_expired() {
            self.status = StatusMessage::Idle;
        }
        if self.theme_dirty {
            theme::install(ctx, self.dataset.settings.theme);
            self.theme_dirty = false;
            self.mark_dataset_dirty();
        }

        theme::paint_background(ctx);
        self.window_titlebar(ctx);
        self.toolbar(ctx);
        self.status_bar(ctx);
        self.left_panel(ctx);
        self.inspector(ctx);
        self.editor_panel(ctx);
        self.resize_edges(ctx);
        self.dialogs(ctx);

        if !self.refreshing.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(200));
        } else {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush_all();
    }
}

fn tree_rows(nodes: &[HostsNode], collapsed: &HashSet<String>, search: &str) -> Vec<TreeRow> {
    if !search.is_empty() {
        return switchhosts_core::flatten_nodes(nodes)
            .into_iter()
            .filter(|node| node.title.to_lowercase().contains(&search.to_lowercase()))
            .map(|node| TreeRow {
                id: node.id.clone(),
                title: node.title.clone(),
                depth: 0,
                on: node.on,
                kind: kind_tag(node),
                has_children: node.children().is_some_and(|children| !children.is_empty()),
                collapsed: false,
            })
            .collect();
    }

    fn walk(
        nodes: &[HostsNode],
        collapsed: &HashSet<String>,
        depth: usize,
        rows: &mut Vec<TreeRow>,
    ) {
        for node in nodes {
            let is_collapsed = collapsed.contains(&node.id);
            let has_children = node.children().is_some_and(|children| !children.is_empty());
            rows.push(TreeRow {
                id: node.id.clone(),
                title: node.title.clone(),
                depth,
                on: node.on,
                kind: kind_tag(node),
                has_children,
                collapsed: is_collapsed,
            });
            if !is_collapsed {
                if let Some(children) = node.children() {
                    walk(children, collapsed, depth + 1, rows);
                }
            }
        }
    }

    let mut rows = Vec::new();
    walk(nodes, collapsed, 0, &mut rows);
    rows
}

fn kind_tag(node: &HostsNode) -> NodeKindTag {
    match &node.kind {
        NodeKind::Local => NodeKindTag::Local,
        NodeKind::Remote { .. } => NodeKindTag::Remote,
        NodeKind::Group { .. } => NodeKindTag::Group,
        NodeKind::Folder { .. } => NodeKindTag::Folder,
    }
}

fn subtree_leaf_ids(node: &HostsNode) -> Vec<String> {
    let mut ids = Vec::new();
    fn walk(node: &HostsNode, ids: &mut Vec<String>) {
        if node.is_leaf() {
            ids.push(node.id.clone());
        }
        if let Some(children) = node.children() {
            for child in children {
                walk(child, ids);
            }
        }
    }
    walk(node, &mut ids);
    ids
}

fn duplicate_subtree(storage: &Storage, mut node: HostsNode) -> Result<HostsNode, String> {
    let content = if node.is_leaf() {
        Some(
            storage
                .read_entry(&node.id)
                .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };
    node.id = uuid::Uuid::new_v4().to_string();
    if let Some(content) = content {
        storage
            .write_entry(&node.id, &content)
            .map_err(|error| error.to_string())?;
    }
    if let Some(children) = node.children_mut() {
        for child in children.iter_mut() {
            *child = duplicate_subtree(storage, child.clone())?;
        }
    }
    Ok(node)
}
