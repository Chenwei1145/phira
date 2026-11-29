use crate::{
    client::{Chart, Ptr, UserManager},
    dir, get_data,
    mp::L10N_LOCAL,
    scene::{Downloading, SongScene, RECORD_ID},
};
use anyhow::{anyhow, Context, Result};
use inputbox::InputBox;
use macroquad::prelude::*;
use phira_mp_client::Client;
use phira_mp_common::{RoomId, RoomState};
use prpr::{
    config::Mods,
    core::{Smooth, Tweenable},
    ext::{poll_future, semi_black, semi_white, LocalTask, RectExt, SafeTexture},
    info::ChartInfo,
    scene::{request_input, return_input, show_error, show_message, take_input, GameMode, NextScene},
    task::Task,
    time::TimeManager,
    ui::{DRectButton, DrawText},
    ui::{Scroll, Ui},
};
use smallvec::SmallVec;
use std::{
    fs::File,
    path::Path,
    sync::{atomic::Ordering, Arc},
};
use tracing::warn;

const ENTER_TRANSIT: f32 = 0.5;
const USER_LIST_TRANSIT: f32 = 0.4;
const WIDTH: f32 = 1.6;

const CHAT_ENABLED: bool = cfg!(feature = "chat");
const CHAT_MAX_BYTES: usize = 200;

// Keep reading history in place; only follow new messages near the bottom.
#[derive(Default)]
struct ChatViewport {
    content_height: f32,
    viewport_height: f32,
    rendered_messages: usize,
    unread: usize,
    jump_requested: bool,
}

impl ChatViewport {
    fn at_bottom(&self, offset: f32) -> bool {
        offset + self.viewport_height + 0.06 >= self.content_height
    }

    fn layout(&mut self, count: usize, content_height: f32, viewport_height: f32, offset: f32) -> Option<f32> {
        let follow = self.jump_requested || self.at_bottom(offset);
        let added = count.saturating_sub(self.rendered_messages);
        let changed = added > 0 || (self.content_height - content_height).abs() > 0.001 || (self.viewport_height - viewport_height).abs() > 0.001;
        self.content_height = content_height;
        self.viewport_height = viewport_height;
        self.rendered_messages = count;
        if follow {
            self.unread = 0;
        } else {
            self.unread = self.unread.saturating_add(added);
        }
        let target = (follow && (changed || self.jump_requested)).then_some((content_height - viewport_height).max(0.));
        self.jump_requested = false;
        target
    }
}

fn chat_message(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn should_clear_sent_draft(draft: &str, sent: Option<&str>) -> bool {
    sent == Some(draft.trim())
}

fn screen_size() -> (u32, u32) {
    (screen_width() as u32, screen_height() as u32)
}

struct Message {
    content: String,
    y: f32,
    bottom: f32,
    color: Color,
}

impl Message {
    pub fn text<'a, 's, 'ui>(&'s self, ui: &'ui mut Ui<'a>, mw: f32) -> DrawText<'a, 's, 'ui> {
        ui.text(&self.content)
            .pos(0., self.y)
            .size(0.4)
            .color(self.color)
            .max_width(mw)
            .multiline()
    }
}

pub struct MPPanel {
    pub client: Option<Arc<Client>>,

    side_enter_time: f32,

    msg_scroll: Scroll,
    msgs: Vec<Message>,
    msgs_dirty_from: usize,
    last_screen_size: (u32, u32),
    history: ChatViewport,
    latest_btn: DRectButton,
    copy_room_btn: DRectButton,
    close_btn: DRectButton,

    connect_btn: DRectButton,
    connect_task: Option<Task<Result<Client>>>,

    create_room_btn: DRectButton,
    create_room_task: Option<Task<Result<()>>>,
    join_room_btn: DRectButton,
    join_room_task: Option<Task<Result<RoomState>>>,
    leave_room_btn: DRectButton,

    disconnect_btn: DRectButton,

    request_start_btn: DRectButton,
    lock_room_btn: DRectButton,
    cycle_room_btn: DRectButton,

    ready_btn: DRectButton,
    cancel_ready_btn: DRectButton,

    chat_text: String,
    chat_btn: DRectButton,
    chat_send_btn: DRectButton,
    chat_task: Option<Task<Result<()>>>,
    chat_sent_text: Option<String>,

    download_task: Option<Task<Result<Arc<Chart>>>>,
    downloading: Option<Downloading>,
    // true for request_start, false for ready
    download_next: bool,

    chart_id: Option<i32>,
    game_start_consumed: bool,
    need_upload: bool,
    entered: bool,

    next_scene: Option<NextScene>,

    task: Option<Task<Result<()>>>,

    scene_task: LocalTask<Result<NextScene>>,

    user_list_btn: DRectButton,
    user_list_p: Smooth<f32>,
    user_list_scroll: Scroll,
    user_list_close_btn: DRectButton,
    user_list_bounds: Option<Rect>,
    icon_user: SafeTexture,
}

impl MPPanel {
    pub fn new(icon_user: SafeTexture) -> Self {
        Self {
            client: None,

            side_enter_time: f32::INFINITY,

            msg_scroll: Scroll::new(),
            msgs: Vec::new(),
            msgs_dirty_from: 0,
            last_screen_size: screen_size(),
            history: ChatViewport::default(),
            latest_btn: DRectButton::new(),
            copy_room_btn: DRectButton::new(),
            close_btn: DRectButton::new(),

            connect_btn: DRectButton::new(),
            connect_task: None,

            create_room_btn: DRectButton::new(),
            create_room_task: None,
            join_room_btn: DRectButton::new(),
            join_room_task: None,
            leave_room_btn: DRectButton::new(),

            disconnect_btn: DRectButton::new(),

            request_start_btn: DRectButton::new(),
            lock_room_btn: DRectButton::new(),
            cycle_room_btn: DRectButton::new(),

            ready_btn: DRectButton::new(),
            cancel_ready_btn: DRectButton::new(),

            chat_text: String::new(),
            chat_btn: DRectButton::new().with_delta(-0.002),
            chat_send_btn: DRectButton::new(),
            chat_task: None,
            chat_sent_text: None,

            download_task: None,
            downloading: None,
            download_next: false,

            chart_id: None,
            game_start_consumed: false,
            need_upload: false,
            entered: false,

            next_scene: None,

            task: None,

            scene_task: None,

            user_list_btn: DRectButton::new(),
            user_list_p: Smooth::default(),
            user_list_scroll: Scroll::new(),
            user_list_close_btn: DRectButton::new(),
            user_list_bounds: None,
            icon_user,
        }
    }

    fn clone_client(&self) -> Arc<Client> {
        Arc::clone(self.client.as_ref().unwrap())
    }

    fn has_task(&self) -> bool {
        self.connect_task.is_some()
            || self.create_room_task.is_some()
            || self.join_room_task.is_some()
            || self.download_task.is_some()
            || self.task.is_some()
            || self.scene_task.is_some()
    }

    fn connect(&mut self) {
        if get_data().tokens.is_none() {
            show_message(mtl!("connect-must-login")).error();
            return;
        }
        let addr = get_data().config.mp_address.clone();
        self.connect_task = Some(Task::new(async move {
            let token = crate::client::Client::authenticated_token().await?;
            let client = Client::from_address(&addr).await?;
            client
                .authenticate(token)
                .await
                .with_context(|| anyhow!(mtl!("connect-authenticate-failed")))?;
            Ok(client)
        }));
    }

    fn create_room(&mut self, id: RoomId) {
        let client = self.clone_client();
        self.create_room_task = Some(Task::new(async move {
            client.create_room(id).await?;
            Ok(())
        }));
    }

    pub fn select_chart(&mut self, id: i32) {
        let client = self.clone_client();
        if !client.blocking_is_host().unwrap() {
            show_message(mtl!("select-chart-host-only")).error();
            return;
        }
        if !matches!(client.blocking_room_state(), Some(RoomState::SelectChart(_))) {
            show_message(mtl!("select-chart-not-now")).error();
            return;
        }
        self.task = Some(Task::new(async move {
            client.select_chart(id).await.with_context(|| mtl!("select-chart-failed"))?;
            Ok(())
        }));
    }

    fn request_start(&mut self) {
        if matches!(self.client.as_ref().unwrap().blocking_room_state().unwrap(), RoomState::SelectChart(None)) {
            show_message(mtl!("request-start-no-chart")).error();
            return;
        }
        self.check_download(true);
    }

    fn check_download(&mut self, next: bool) {
        let id = self.chart_id.unwrap();
        self.download_next = next;
        self.download_task = Some(Task::new(async move { Ptr::new(id).fetch().await }));
    }

    fn post_download(&mut self) {
        let client = self.clone_client();
        if self.download_next {
            self.task = Some(Task::new(async move {
                client.request_start().await.with_context(|| mtl!("request-start-failed"))?;
                Ok(())
            }));
        } else {
            self.task = Some(Task::new(async move {
                client.ready().await.with_context(|| mtl!("ready-failed"))?;
                Ok(())
            }));
        }
    }
}

impl MPPanel {
    #[inline]
    pub fn in_room(&self) -> bool {
        self.client.as_ref().is_some_and(|it| it.blocking_room_id().is_some())
    }

    #[inline]
    pub fn show(&mut self, rt: f32) {
        self.side_enter_time = rt;
    }

    pub fn enter(&mut self) {
        self.entered = true;
    }

    pub fn touch(&mut self, tm: &mut TimeManager, touch: &Touch) -> bool {
        let t = tm.now() as f32;
        if self.side_enter_time.is_infinite() {
            return false;
        }
        if self.user_list_p.transiting(t) {
            return true;
        }
        if *self.user_list_p.to() > 0.5 {
            if self.user_list_close_btn.touch(touch, t) {
                self.user_list_p.goto(0., t, USER_LIST_TRANSIT);
                return true;
            }
            if self.user_list_scroll.touch(touch, t) {
                return true;
            }
            if touch.phase == TouchPhase::Ended && self.user_list_bounds.is_some_and(|r| !r.contains(touch.position)) {
                self.user_list_p.goto(0., t, USER_LIST_TRANSIT);
            }
            return true;
        }
        if !(self.side_enter_time > 0. && tm.real_time() as f32 > self.side_enter_time + ENTER_TRANSIT) {
            return true;
        }
        if self.has_task() {
            return true;
        }
        if self.close_btn.touch(touch, t) {
            self.side_enter_time = -tm.real_time() as f32;
            return true;
        }
        if let Some(dl) = &mut self.downloading {
            if dl.touch(touch, t) {
                self.downloading = None;
                return true;
            }
        }
        if touch.position.x + 1. > WIDTH {
            self.side_enter_time = -tm.real_time() as f32;
            return true;
        }
        if self.client.is_none() && self.connect_btn.touch(touch, t) {
            self.connect();
            return true;
        }
        if let Some(client) = &self.client {
            if self.copy_room_btn.touch(touch, t) {
                if let Some(id) = client.blocking_room_id() {
                    unsafe { get_internal_gl() }.quad_context.clipboard_set(&id.to_string());
                    show_message(mtl!("room-id-copied")).ok();
                }
                return true;
            }
            if self.latest_btn.touch(touch, t) {
                self.history.jump_requested = true;
                return true;
            }
            if self.msg_scroll.touch(touch, t) {
                return true;
            }
            if let Some(state) = client.blocking_state() {
                if self.user_list_btn.touch(touch, t) {
                    self.user_list_scroll.y_scroller.reset();
                    self.user_list_p.goto(1., t, USER_LIST_TRANSIT);
                    state.users.keys().copied().for_each(UserManager::request);
                    return true;
                }
                if CHAT_ENABLED && self.chat_btn.touch(touch, t) {
                    request_input("chat", InputBox::new().default_text(&self.chat_text));
                    return true;
                }
                if CHAT_ENABLED && self.chat_send_btn.touch(touch, t) {
                    if self.chat_task.is_some() {
                        return true;
                    }
                    if let Some(text) = chat_message(&self.chat_text) {
                        if text.len() > CHAT_MAX_BYTES {
                            show_message(mtl!("chat-too-long", "limit" => CHAT_MAX_BYTES as i64)).error();
                            return true;
                        }
                        let client = Arc::clone(client);
                        self.chat_sent_text = Some(text.clone());
                        self.history.jump_requested = true;
                        self.chat_task = Some(Task::new(async move { client.chat(text).await }));
                    } else {
                        show_message(mtl!("chat-empty")).error();
                    }
                    return true;
                }
                // Reading, copying the room ID and editing a draft stay available
                // while sending, but do not switch rooms underneath a pending chat.
                if self.chat_task.is_some() {
                    return true;
                }
                let is_host = state.is_host;
                match state.state {
                    RoomState::SelectChart(_) => {
                        if is_host {
                            if self.request_start_btn.touch(touch, t) {
                                self.request_start();
                                return true;
                            }
                            if self.lock_room_btn.touch(touch, t) {
                                let to = !state.locked;
                                let client = self.clone_client();
                                self.task = Some(Task::new(async move { client.lock_room(to).await.with_context(|| mtl!("lock-room-failed")) }));
                                return true;
                            }
                            if self.cycle_room_btn.touch(touch, t) {
                                let to = !state.cycle;
                                let client = self.clone_client();
                                self.task = Some(Task::new(async move { client.cycle_room(to).await.with_context(|| mtl!("cycle-room-failed")) }));
                                return true;
                            }
                        }
                        if self.leave_room_btn.touch(touch, t) {
                            let client = self.clone_client();
                            self.task = Some(Task::new(async move { client.leave_room().await }));
                            return true;
                        }
                    }
                    RoomState::WaitingForReady => {
                        if client.blocking_is_ready().unwrap() {
                            if self.cancel_ready_btn.touch(touch, t) {
                                let client = self.clone_client();
                                self.task = Some(Task::new(async move { client.cancel_ready().await }));
                                return true;
                            }
                        } else if self.ready_btn.touch(touch, t) {
                            self.check_download(false);
                            return true;
                        }
                    }
                    _ => {}
                }
            } else {
                if self.chat_task.is_some() {
                    return true;
                }
                if self.create_room_btn.touch(touch, t) {
                    request_input("room_id", InputBox::new());
                    return true;
                }
                if self.join_room_btn.touch(touch, t) {
                    request_input("join_room", InputBox::new());
                    return true;
                }
                if self.disconnect_btn.touch(touch, t) {
                    self.client = None;
                    self.msgs.clear();
                    self.msgs_dirty_from = 0;
                    self.history = ChatViewport::default();
                    self.msg_scroll.y_scroller.reset();
                    self.msg_scroll.y_scroller.goto = None;
                    return true;
                }
            }
            if client.ping_fail_count() >= 2 && self.connect_task.is_none() {
                warn!("lost connection, reconnecting…");
                show_message(mtl!("reconnect")).warn();
                self.connect();
            }
        }
        true
    }

    pub fn update(&mut self, tm: &mut TimeManager) -> Result<()> {
        let t = tm.now() as f32;
        if self.side_enter_time < 0. && -tm.real_time() as f32 + ENTER_TRANSIT < self.side_enter_time {
            self.side_enter_time = f32::INFINITY;
        }
        let new_size = screen_size();
        if self.last_screen_size != new_size {
            self.last_screen_size = new_size;
            self.msgs_dirty_from = 0;
        }
        self.msg_scroll.update(t);
        if self.user_list_p.now(t) > 1e-4 {
            self.user_list_scroll.update(t);
        }
        if let Some(client) = &self.client {
            self.msgs.extend(client.blocking_take_messages().into_iter().map(|msg| {
                use phira_mp_common::Message as M;
                match msg {
                    M::Chat { user, content, .. } => Message {
                        content: format!("{}：{content}", client.user_name(user)),
                        y: 0.,
                        bottom: 0.,
                        color: WHITE,
                    },
                    msg => {
                        let content = match msg {
                            M::Chat { .. } => unreachable!(),
                            M::CreateRoom { user } => {
                                mtl!("msg-create-room", "user" => client.user_name(user))
                            }
                            M::JoinRoom { name, .. } => {
                                mtl!("msg-join-room", "user" => name)
                            }
                            M::LeaveRoom { name, .. } => {
                                mtl!("msg-leave-room", "user" => name)
                            }
                            M::NewHost { user } => {
                                mtl!("msg-new-host", "user" => client.user_name(user))
                            }
                            M::SelectChart { user, name, id } => {
                                mtl!("msg-select-chart", "user" => client.user_name(user), "chart" => name, "id" => id)
                            }
                            M::GameStart { user } => {
                                mtl!("msg-game-start", "user" => client.user_name(user))
                            }
                            M::Ready { user } => {
                                mtl!("msg-ready", "user" => client.user_name(user))
                            }
                            M::CancelReady { user } => {
                                mtl!("msg-cancel-ready", "user" => client.user_name(user))
                            }
                            M::CancelGame { user } => {
                                mtl!("msg-cancel-game", "user" => client.user_name(user))
                            }
                            M::StartPlaying => mtl!("msg-start-playing").into_owned(),
                            M::Played { user, score, accuracy, full_combo } => {
                                mtl!("msg-played", "user" => client.user_name(user), "score" => format!("{score:07}"), "accuracy" => format!("{:.2}%", accuracy * 100.), "full-combo" => full_combo.to_string())
                            }
                            M::GameEnd => mtl!("msg-game-end").into_owned(),
                            M::Abort { user } => mtl!("msg-abort", "user" => client.user_name(user)),
                            M::LockRoom { lock } => mtl!("msg-room-lock", "lock" => lock.to_string()),
                            M::CycleRoom { cycle } => mtl!("msg-room-cycle", "cycle" => cycle.to_string()),
                        };
                        Message {
                            content,
                            y: 0.,
                            bottom: 0.,
                            color: semi_white(0.7),
                        }
                    }
                }
            }));
            let state = client.blocking_room_state();
            if matches!(state, Some(RoomState::Playing)) {
                if !self.game_start_consumed {
                    self.game_start_consumed = true;
                    let id = self.chart_id.unwrap();
                    RECORD_ID.store(-1, Ordering::Relaxed);
                    self.need_upload = true;
                    self.entered = false;
                    self.scene_task = SongScene::global_launch(
                        Some(id),
                        &format!("download/{id}"),
                        Mods::default(),
                        GameMode::NoRetry,
                        self.client.as_ref().map(Arc::clone),
                        None,
                        None,
                        false,
                    )?;
                }
            } else {
                self.game_start_consumed = false;
            }
            if let Some(RoomState::SelectChart(chart)) = state {
                self.chart_id = chart;
            }
        }
        if let Some(task) = &mut self.connect_task {
            if let Some(res) = task.take() {
                match res {
                    Ok(client) => {
                        show_message(mtl!("connect-success")).ok();
                        self.client = Some(client.into());
                    }
                    Err(err) => {
                        show_error(err.context(mtl!("connect-failed")));
                    }
                }
                self.connect_task = None;
            }
        }
        if let Some(task) = &mut self.create_room_task {
            if let Some(res) = task.take() {
                match res {
                    Ok(_) => {
                        show_message(mtl!("create-room-success")).ok();
                    }
                    Err(err) => {
                        show_error(err.context(mtl!("create-room-failed")));
                    }
                }
                self.create_room_task = None;
            }
        }
        if let Some(task) = &mut self.download_task {
            if let Some(res) = task.take() {
                match res {
                    Ok(entity) => {
                        let path = format!("download/{}", entity.id);
                        let info_path = format!("{}/{path}/info.yml", dir::charts()?);
                        let should_download = if Path::new(&info_path).exists() {
                            let local_info: ChartInfo = serde_yaml::from_reader(File::open(info_path)?)?;
                            local_info
                                .updated
                                .map_or(entity.updated != entity.created, |local_updated| local_updated != entity.updated)
                        } else {
                            true
                        };
                        if should_download {
                            let info = entity.to_info();
                            self.downloading = Some(SongScene::global_start_download(info, Chart::clone(&entity), {
                                if Path::new(&format!("{}/{path}", dir::charts()?)).exists() {
                                    Some(path)
                                } else {
                                    None
                                }
                            })?);
                        } else {
                            self.post_download();
                        }
                    }
                    Err(err) => {
                        show_error(err.context(mtl!("download-failed")));
                    }
                }
                self.download_task = None;
            }
        }
        if let Some(dl) = &mut self.downloading {
            if let Some(res) = dl.check()? {
                if res.is_some() {
                    self.post_download();
                }
                self.downloading = None;
            }
        }
        if let Some(task) = &mut self.chat_task {
            if let Some(res) = task.take() {
                match res {
                    Ok(_) => {
                        show_message(mtl!("chat-sent")).ok();
                        if should_clear_sent_draft(&self.chat_text, self.chat_sent_text.as_deref()) {
                            self.chat_text.clear();
                        }
                    }
                    Err(err) => {
                        show_error(err.context(mtl!("chat-send-failed")));
                    }
                }
                self.chat_task = None;
                self.chat_sent_text = None;
            }
        }
        if let Some(task) = &mut self.task {
            if let Some(res) = task.take() {
                if let Err(err) = res {
                    show_error(err);
                }
                self.task = None;
            }
        }
        if let Some(task) = &mut self.join_room_task {
            if let Some(res) = task.take() {
                match res {
                    Err(err) => {
                        show_error(err.context(mtl!("join-room-failed")));
                    }
                    Ok(state) => {
                        self.chart_id = match state {
                            RoomState::SelectChart(id) => id,
                            _ => None,
                        };
                    }
                }
                self.join_room_task = None;
            }
        }
        if let Some((id, text)) = take_input() {
            match id.as_str() {
                "chat" => {
                    self.chat_text = text;
                }
                "room_id" => {
                    self.create_room(text.try_into().with_context(|| mtl!("create-invalid-id"))?);
                }
                "join_room" => {
                    let client = self.clone_client();
                    if let Ok(id) = text.try_into() {
                        self.join_room_task = Some(Task::new(async move {
                            client.join_room(id, false).await?;
                            client.room_state().await.ok_or_else(|| anyhow!("expected room state"))
                        }));
                    } else {
                        show_message(mtl!("join-room-invalid-id")).error();
                    }
                }
                _ => return_input(id, text),
            }
        }
        if let Some(task) = &mut self.scene_task {
            if let Some(res) = poll_future(task.as_mut()) {
                match res {
                    Err(err) => {
                        show_error(err);
                    }
                    Ok(scene) => self.next_scene = Some(scene),
                }
                self.scene_task = None;
            }
        }
        if self.need_upload && self.entered {
            let id = RECORD_ID.load(Ordering::Relaxed);
            if id != -1 {
                let client = self.clone_client();
                self.task = Some(Task::new(async move { client.played(id).await }));
            } else {
                let client = self.clone_client();
                self.task = Some(Task::new(async move { client.abort().await }));
            }
            self.need_upload = false;
        }
        Ok(())
    }

    pub fn render(&mut self, tm: &mut TimeManager, ui: &mut Ui) {
        let rt = tm.real_time() as f32;
        let t = tm.now() as f32;
        if self.side_enter_time.is_finite() {
            let p = ((rt - self.side_enter_time.abs()) / ENTER_TRANSIT).min(1.);
            let p = 1. - (1. - p).powi(3);
            let p = if self.side_enter_time < 0. { 1. - p } else { p };
            ui.fill_rect(ui.screen_rect(), semi_black(p * 0.6));
            let w = WIDTH;
            let rt = f32::tween(&-1., &(w - 1.), p);
            ui.scope(|ui| {
                ui.dx(rt - w);
                ui.dy(-ui.top);
                let h = ui.top * 2.;
                let r = Rect::new(0., 0., w, h).feather(-0.02);
                ui.fill_path(&r.rounded(0.02), ui.background());
                let tr = ui.text(mtl!("multiplayer")).pos(0.05, 0.05).draw();
                self.close_btn
                    .render_text(ui, Rect::new(r.right() - 0.2, 0.04, 0.18, 0.08), t, mtl!("panel-close"), 0.4, false);
                let r = Rect::new(r.x, tr.bottom(), r.w, r.bottom() - tr.bottom()).feather(-0.02);
                if self.client.is_none() {
                    let ct = r.center();
                    self.connect_btn
                        .render_text(ui, Rect::new(ct.x, ct.y, 0., 0.).nonuniform_feather(0.14, 0.06), t, mtl!("connect"), 0.5, true);
                } else {
                    self.render_main(tm, ui, r);
                }
            });
        }
        if let Some(dl) = &mut self.downloading {
            dl.render(ui, t);
        }
        if self.has_task() {
            ui.full_loading_simple(t);
        }
    }

    fn render_main(&mut self, tm: &mut TimeManager, ui: &mut Ui, r: Rect) {
        let t = tm.now() as f32;
        let client = self.client.as_ref().unwrap();
        let state = client.blocking_state();
        let summary = Rect::new(r.x, r.y, r.w, 0.15);
        ui.fill_path(&summary.rounded(0.01), semi_black(0.3));
        if let Some(id) = client.blocking_room_id() {
            ui.text(mtl!("room-id", "id" => id.to_string()))
                .pos(summary.x + 0.02, summary.y + 0.012)
                .max_width(summary.w - 0.3)
                .size(0.48)
                .draw();
            self.copy_room_btn.render_text(
                ui,
                Rect::new(summary.right() - 0.25, summary.y + 0.01, 0.23, 0.065),
                t,
                mtl!("room-id-copy"),
                0.35,
                false,
            );
        } else {
            self.copy_room_btn.invalidate();
            ui.text(mtl!("room-lobby")).pos(summary.x + 0.02, summary.y + 0.012).size(0.48).draw();
        }
        let status = if let Some(state) = &state {
            let phase = match state.state {
                RoomState::SelectChart(Some(id)) => mtl!("room-chart", "id" => id),
                RoomState::SelectChart(None) => mtl!("room-selecting").into_owned(),
                RoomState::WaitingForReady => mtl!("room-waiting").into_owned(),
                RoomState::Playing => mtl!("room-playing").into_owned(),
            };
            let role = if state.is_host { mtl!("room-host") } else { mtl!("room-player") };
            let lock = if state.locked { mtl!("room-locked") } else { mtl!("room-open") };
            let mode = if state.cycle { mtl!("room-cycle") } else { mtl!("room-normal") };
            format!("{phase} · {role} · {lock} · {mode}")
        } else {
            mtl!("room-lobby-hint").into_owned()
        };
        ui.text(status)
            .pos(summary.x + 0.02, summary.y + 0.09)
            .max_width(summary.w - 0.04)
            .size(0.34)
            .color(semi_white(0.8))
            .draw();

        // A wider, stable action rail avoids squeezing translated labels into
        // the old 20%-width column. Keep room actions separate from the composer.
        let body = Rect::new(r.x, summary.bottom() + 0.02, r.w, (r.bottom() - summary.bottom() - 0.02).max(0.1));
        let rail_width = 0.4;
        let composing = CHAT_ENABLED && state.is_some();
        let mr = Rect::new(body.x, body.y, body.w - rail_width - 0.025, (body.h - if composing { 0.11 } else { 0. }).max(0.06));
        ui.fill_path(&mr.rounded(0.01), semi_black(0.4));
        ui.text(mtl!("chat-history"))
            .pos(mr.x + 0.015, mr.y + 0.01)
            .size(0.36)
            .color(semi_white(0.75))
            .draw();
        ui.scope(|ui| {
            let mr = Rect::new(mr.x + 0.015, mr.y + 0.08, mr.w - 0.03, (mr.h - 0.095).max(0.02));
            ui.dx(mr.x);
            ui.dy(mr.y);
            let mut y = if self.msgs_dirty_from == 0 {
                0.
            } else {
                self.msgs.get(self.msgs_dirty_from - 1).map_or(0., |it| it.bottom)
            };
            for msg in &mut self.msgs[self.msgs_dirty_from..] {
                msg.y = y + 0.02;
                msg.bottom = msg.text(ui, mr.w).measure().bottom();
                y = msg.bottom;
            }
            let height = self.msgs.last().map_or(0., |it| it.bottom + 0.03);
            let reader_offset = self.msg_scroll.y_scroller.goto.unwrap_or(self.msg_scroll.y_scroller.offset);
            if let Some(target) = self.history.layout(self.msgs.len(), height, mr.h, reader_offset) {
                self.msg_scroll.y_scroller.goto = Some(target);
            }
            self.msgs_dirty_from = self.msgs.len();
            self.msg_scroll.size((mr.w, mr.h));
            let offset = self.msg_scroll.y_scroller.offset;
            self.msg_scroll.render(ui, |ui| {
                if self.msgs.is_empty() {
                    ui.text(mtl!("chat-history-empty"))
                        .pos(0., 0.02)
                        .size(0.4)
                        .color(semi_white(0.5))
                        .max_width(mr.w)
                        .multiline()
                        .draw();
                }
                for msg in &self.msgs {
                    if msg.bottom < offset {
                        continue;
                    }
                    if msg.y > offset + mr.h {
                        break;
                    }
                    msg.text(ui, mr.w).draw();
                }
                (mr.w, height)
            });
        });

        let reader_offset = self.msg_scroll.y_scroller.goto.unwrap_or(self.msg_scroll.y_scroller.offset);
        if !self.history.at_bottom(reader_offset) || self.history.unread > 0 {
            let label = if self.history.unread > 0 {
                mtl!("chat-unread", "count" => self.history.unread as i64)
            } else {
                mtl!("chat-latest").into_owned()
            };
            self.latest_btn
                .render_text(ui, Rect::new(mr.right() - 0.31, mr.y + 0.005, 0.3, 0.065), t, label, 0.33, true);
        } else {
            self.latest_btn.invalidate();
        }

        if composing {
            let lw = 0.21;
            let h = 0.09;
            let br = Rect::new(body.x, body.bottom() - h, mr.w - lw - 0.02, h);
            self.chat_btn.render_input(ui, br, t, &self.chat_text, mtl!("chat-placeholder"), 0.44);
            let br = Rect::new(mr.right() - lw, br.y, lw, br.h);
            let sending = self.chat_task.is_some();
            let label = if sending { mtl!("chat-sending") } else { mtl!("chat-send") };
            self.chat_send_btn
                .render_text(ui, br, t, label, 0.4, !sending && !self.chat_text.trim().is_empty());
        } else {
            self.chat_btn.invalidate();
            self.chat_send_btn.invalidate();
        }

        let gap = 0.015;
        let button_height = ((body.h - gap * 4.) / 5.).clamp(0.04, 0.095);
        let mut br = Rect::new(mr.right() + 0.025, body.y, rail_width, button_height);
        let mut btns = SmallVec::<[(&mut DRectButton, String); 5]>::new();
        let mut leave_visible = false;
        if let Some(state) = &state {
            match state.state {
                RoomState::SelectChart(_) => {
                    if state.is_host {
                        btns.push((&mut self.request_start_btn, mtl!("request-start").into_owned()));
                        btns.push((&mut self.lock_room_btn, mtl!("lock-room", "current" => state.locked.to_string())));
                        btns.push((&mut self.cycle_room_btn, mtl!("cycle-room", "current" => state.cycle.to_string())));
                    }
                    leave_visible = true;
                }
                RoomState::WaitingForReady => {
                    if client.blocking_is_ready().unwrap() {
                        btns.push((&mut self.cancel_ready_btn, mtl!("cancel-ready").into_owned()));
                    } else {
                        btns.push((&mut self.ready_btn, mtl!("ready").into_owned()));
                    }
                }
                _ => {}
            }
            btns.insert(usize::from(!btns.is_empty()), (&mut self.user_list_btn, mtl!("user-list-count", "count" => state.users.len() as i64)));
        } else {
            btns.push((&mut self.create_room_btn, mtl!("create-room").into_owned()));
            btns.push((&mut self.join_room_btn, mtl!("join-room").into_owned()));
            btns.push((&mut self.disconnect_btn, mtl!("disconnect").into_owned()));
        }
        for (index, (btn, text)) in btns.into_iter().enumerate() {
            let primary = index == 0
                && state
                    .as_ref()
                    .is_none_or(|it| it.is_host || matches!(it.state, RoomState::WaitingForReady));
            btn.render_text(ui, br, t, text, 0.43, primary);
            br.y += br.h + gap;
        }
        if leave_visible {
            let br = Rect::new(br.x, body.bottom() - button_height, br.w, button_height);
            self.leave_room_btn
                .render_text_color(ui, br, t, mtl!("leave-room"), 0.43, false, Color::new(1., 0.6, 0.6, 1.));
        }

        let p = self.user_list_p.now(t);
        if p > 1e-4 {
            ui.abs_scope(|ui| {
                ui.alpha(p, |ui| {
                    let Some(state) = client.blocking_state() else { return };
                    let mut users: Vec<_> = state.users.values().cloned().collect();
                    users.sort_by_key(|user| user.id);
                    let n = users.len();
                    let columns = n.clamp(1, 3);
                    let rn = n.div_ceil(columns);
                    ui.fill_rect(ui.screen_rect(), semi_black(p * 0.4));

                    let mut iter = users.into_iter();
                    let h = 0.14;
                    let w = 0.48;
                    let pad = 0.03;
                    let width = w * columns as f32 + pad * (columns - 1) as f32;
                    let viewport_height = (ui.top * 2. - 0.28).max(h);
                    let bounds = Rect::new(-width / 2. - 0.025, -ui.top + 0.04, width + 0.05, viewport_height + 0.18);
                    self.user_list_bounds = Some(bounds);
                    ui.fill_path(&bounds.rounded(0.02), ui.background());
                    ui.text(mtl!("user-list-count", "count" => n as i64))
                        .pos(bounds.x + 0.025, bounds.y + 0.02)
                        .max_width(bounds.w - 0.24)
                        .size(0.45)
                        .draw();
                    self.user_list_close_btn.render_text(
                        ui,
                        Rect::new(bounds.right() - 0.19, bounds.y + 0.015, 0.17, 0.075),
                        t,
                        mtl!("user-list-close"),
                        0.36,
                        false,
                    );
                    ui.dx(-width / 2.);
                    ui.dy(-ui.top + 0.17);
                    self.user_list_scroll.size((width, viewport_height));
                    self.user_list_scroll.render(ui, |ui| {
                        for i in 0..rn {
                            let cn = (n - i * columns).min(columns);
                            let row_width = w * cn as f32 + pad * (cn - 1) as f32;
                            let row_offset = (width - row_width) / 2.;
                            for j in 0..cn {
                                let r = Rect::new(row_offset + j as f32 * (w + pad), i as f32 * (h + pad), w, h);
                                let Some(user) = iter.next() else { unreachable!() };
                                ui.avatar(r.x + 0.055, r.center().y, 0.04, t, UserManager::opt_avatar(user.id, &self.icon_user));
                                ui.text(user.name)
                                    .pos(r.x + 0.105, r.center().y)
                                    .anchor(0., 0.5)
                                    .no_baseline()
                                    .max_width(0.36)
                                    .size(0.55)
                                    .draw();
                            }
                        }
                        (width, (rn as f32 * (h + pad) - pad).max(0.))
                    });
                });
            });
        }
    }

    #[inline]
    pub fn next_scene(&mut self) -> Option<NextScene> {
        self.next_scene.take()
    }
}

#[cfg(test)]
mod tests {
    use super::{chat_message, should_clear_sent_draft, ChatViewport, CHAT_MAX_BYTES};

    #[test]
    fn follows_new_messages_at_bottom() {
        let mut history = ChatViewport::default();
        assert_eq!(history.layout(10, 2., 0.5, 0.), Some(1.5));
        assert!(history.layout(11, 2.2, 0.5, 1.5).is_some_and(|offset| (offset - 1.7).abs() < 1e-5));
        assert_eq!(history.unread, 0);
    }

    #[test]
    fn preserves_reading_position_and_counts_unread_once() {
        let mut history = ChatViewport::default();
        history.layout(10, 2., 0.5, 0.);
        assert_eq!(history.layout(12, 2.4, 0.5, 0.3), None);
        assert_eq!(history.unread, 2);
        assert_eq!(history.layout(12, 2.4, 0.5, 0.3), None);
        assert_eq!(history.unread, 2);
        history.layout(12, 2.5, 0.4, 0.3);
        assert_eq!(history.unread, 2);
    }

    #[test]
    fn latest_button_resumes_following() {
        let mut history = ChatViewport::default();
        history.layout(10, 2., 0.5, 0.);
        history.layout(12, 2.4, 0.5, 0.3);
        history.jump_requested = true;
        assert!(history.layout(12, 2.4, 0.5, 0.3).is_some_and(|offset| (offset - 1.9).abs() < 1e-5));
        assert_eq!(history.unread, 0);
        assert!(!history.jump_requested);
    }

    #[test]
    fn reaching_bottom_clears_unread() {
        let mut history = ChatViewport::default();
        history.layout(10, 2., 0.5, 0.);
        history.layout(12, 2.4, 0.5, 0.3);
        history.layout(12, 2.4, 0.5, 1.9);
        assert_eq!(history.unread, 0);
    }

    #[test]
    fn short_history_never_scrolls_negative() {
        let mut history = ChatViewport::default();
        assert_eq!(history.layout(1, 0.1, 0.5, 0.), Some(0.));
    }

    #[test]
    fn trims_chat_and_rejects_unicode_whitespace() {
        assert_eq!(chat_message(" \n\t\u{3000}"), None);
        assert_eq!(chat_message("  hello 世界  "), Some("hello 世界".to_owned()));
    }

    #[test]
    fn respects_protocol_utf8_byte_limit() {
        assert_eq!(chat_message(&"a".repeat(CHAT_MAX_BYTES)).unwrap().len(), CHAT_MAX_BYTES);
        assert!(chat_message(&"中".repeat(66)).unwrap().len() <= CHAT_MAX_BYTES);
        assert!(chat_message(&"中".repeat(67)).unwrap().len() > CHAT_MAX_BYTES);
    }

    #[test]
    fn keeps_draft_edited_while_sending() {
        assert!(should_clear_sent_draft(" first ", Some("first")));
        assert!(!should_clear_sent_draft("next message", Some("first")));
        assert!(!should_clear_sent_draft("unsent", None));
    }
}
