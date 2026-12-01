//! Pick a local checkout and replace the city only after successfully reading its snapshot.
#[cfg(not(target_arch = "wasm32"))]
use bevy::{
    clipboard::Clipboard,
    ecs::system::NonSendMarker,
    input_focus::{FocusCause, InputFocus},
    text::EditableText,
    ui::RelativeCursorPosition,
};
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Mutex, mpsc};

use bevy::ui_widgets::{Activate, observe};

use super::*;
#[cfg(not(target_arch = "wasm32"))]
use repository_choices::Source;

#[derive(Resource)]
pub(super) struct RepositoryPicker {
    requested: Option<PickerAction>,
    status: String,
    #[cfg(not(target_arch = "wasm32"))]
    pending: Option<native_github::Job<native_github::Snapshot>>,
    #[cfg(not(target_arch = "wasm32"))]
    comments: Option<native_github::Job<Vec<review_notes::Note>>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub github: Option<native_github::Target>,
    #[cfg(not(target_arch = "wasm32"))]
    github_file: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    folder: Option<FolderSelection>,
    #[cfg(not(target_arch = "wasm32"))]
    local: Option<native_github::Job<Repository>>,
    #[cfg(not(target_arch = "wasm32"))]
    session: Option<native_github::Session>,
    #[cfg(not(target_arch = "wasm32"))]
    restoring: Option<native_github::Job<Option<native_github::Session>>>,
    #[cfg(not(target_arch = "wasm32"))]
    queued_github: Option<(native_github::Target, String, String, Option<String>)>,
    #[cfg(not(target_arch = "wasm32"))]
    auth_error: String,
    #[cfg(not(target_arch = "wasm32"))]
    device: Option<native_github::Job<native_github::DeviceCode>>,
    #[cfg(not(target_arch = "wasm32"))]
    login: Option<native_github::Job<native_github::Session>>,
    #[cfg(not(target_arch = "wasm32"))]
    view: Option<RepositoryView>,
    #[cfg(not(target_arch = "wasm32"))]
    action: Option<PanelAction>,
    #[cfg(not(target_arch = "wasm32"))]
    blocked: bool,
    #[cfg(not(target_arch = "wasm32"))]
    sign_in_code: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    code_copied: bool,
    #[cfg(not(target_arch = "wasm32"))]
    choices: repository_choices::Picker,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(PartialEq, Eq)]
pub(super) enum AuthPrompt {
    SignIn,
    Copy(String),
    Message(String),
}

#[derive(Clone, Copy)]
enum PickerAction {
    #[cfg(target_os = "macos")]
    Folder,
    Revision,
    #[cfg(not(target_arch = "wasm32"))]
    Menu,
}

#[derive(Component)]
pub(super) struct RepositoryStatus;

impl RepositoryPicker {
    pub(super) fn new(status: String) -> Self {
        Self {
            requested: None,
            status,
            #[cfg(not(target_arch = "wasm32"))]
            pending: None,
            #[cfg(not(target_arch = "wasm32"))]
            comments: None,
            #[cfg(not(target_arch = "wasm32"))]
            github: None,
            #[cfg(not(target_arch = "wasm32"))]
            github_file: None,
            #[cfg(not(target_arch = "wasm32"))]
            folder: None,
            #[cfg(not(target_arch = "wasm32"))]
            local: None,
            #[cfg(not(target_arch = "wasm32"))]
            session: None,
            #[cfg(not(target_arch = "wasm32"))]
            restoring: None,
            #[cfg(not(target_arch = "wasm32"))]
            queued_github: None,
            #[cfg(not(target_arch = "wasm32"))]
            auth_error: String::new(),
            #[cfg(not(target_arch = "wasm32"))]
            device: None,
            #[cfg(not(target_arch = "wasm32"))]
            login: None,
            #[cfg(not(target_arch = "wasm32"))]
            view: None,
            #[cfg(not(target_arch = "wasm32"))]
            action: None,
            #[cfg(not(target_arch = "wasm32"))]
            blocked: false,
            #[cfg(not(target_arch = "wasm32"))]
            sign_in_code: None,
            #[cfg(not(target_arch = "wasm32"))]
            code_copied: false,
            #[cfg(not(target_arch = "wasm32"))]
            choices: repository_choices::Picker::default(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn blocks_controls(&self) -> bool {
        self.blocked
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn smoke_open(&mut self) {
        self.requested = Some(PickerAction::Revision);
        self.choices.sample_library();
        self.sign_in_code = Some("ABCD-1234".into());
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn smoke_review(&mut self) {
        self.github =
            native_github::Target::parse("https://github.com/example/repo-city/pull/1").ok();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn restore_session(&mut self) {
        self.restoring = Some(native_github::restore_session());
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn request_sign_in(&mut self) {
        if native_github::token(self.session.as_ref()).is_none()
            && self.device.is_none()
            && self.login.is_none()
            && self.restoring.is_none()
        {
            self.auth_error.clear();
            self.device = Some(native_github::request_sign_in());
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn copy_code(&mut self, clipboard: &mut Clipboard) {
        if let Some(code) = &self.sign_in_code {
            match clipboard.set_text(code.as_str()) {
                Ok(()) => self.code_copied = true,
                Err(_) => {
                    self.auth_error = "Couldn't copy the code. Type it in the GitHub tab.".into()
                }
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn auth_prompt(&self) -> AuthPrompt {
        if let Some(code) = &self.sign_in_code {
            let feedback = if self.code_copied {
                "Copied"
            } else {
                "Click to copy"
            };
            AuthPrompt::Copy(format!("{code} | {feedback}"))
        } else if let Some(session) = self.session.as_ref().filter(|session| session.valid()) {
            AuthPrompt::Message(format!("@{}", session.login))
        } else if self.restoring.is_some() {
            AuthPrompt::Message("Restoring GitHub session…".into())
        } else if self.device.is_some() {
            AuthPrompt::Message("Requesting a code…".into())
        } else {
            AuthPrompt::SignIn
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn auth_message(&self) -> &str {
        if !self.auth_error.is_empty() {
            &self.auth_error
        } else if self.sign_in_code.is_some() {
            "Paste the code in the GitHub tab."
        } else {
            ""
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn invalidate_session(&mut self) {
        self.session = None;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn can_publish(&self) -> bool {
        self.github
            .as_ref()
            .is_some_and(native_github::Target::is_pull)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn publication(&self) -> Option<(native_github::Target, String)> {
        if !self.can_publish() {
            return None;
        }
        Some((
            self.github.as_ref()?.clone(),
            native_github::token(self.session.as_ref())?,
        ))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn party_credentials(&self) -> Option<(native_github::Target, String)> {
        Some((
            self.github.as_ref()?.clone(),
            native_github::token(self.session.as_ref())?,
        ))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn party_token(&self) -> Option<String> {
        native_github::token(self.session.as_ref())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn open_party(&mut self, comparison: &serde_json::Value) -> Result<(), String> {
        let owner = comparison["owner"]
            .as_str()
            .ok_or("Missing room repository.")?;
        let name = comparison["repo"]
            .as_str()
            .ok_or("Missing room repository.")?;
        let mut url = format!("{owner}/{name}");
        if let Some(number) = comparison["pr_number"].as_u64() {
            url.push_str(&format!("/pull/{number}"));
        }
        let target = native_github::Target::parse(&url)?;
        let head_repository = match (
            comparison["head_owner"].as_str(),
            comparison["head_repo"].as_str(),
        ) {
            (Some(owner), Some(name)) => {
                Some(native_github::Target::parse(&format!("{owner}/{name}"))?)
            }
            _ => None,
        };
        let head = comparison["head_sha"]
            .as_str()
            .ok_or("Missing room revision.")?
            .to_owned();
        let base = comparison["base_sha"]
            .as_str()
            .ok_or("Missing room base.")?
            .to_owned();
        self.status = "Loading the room's exact comparison…".into();
        self.pending = Some(native_github::open_pinned(
            target,
            self.party_token(),
            head,
            base,
            head_repository,
        ));
        self.github_file = None;
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn party_loading(&self) -> bool {
        self.pending.is_some()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn compare_commits(&mut self, root: PathBuf, before: String, after: String) {
        self.status = "Loading selected commits…".into();
        self.local = Some(native_github::Job::spawn(move || {
            load(&root, &after, Some(&before))
        }));
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn open_github(
        &mut self,
        input: &str,
        revision: &str,
        base: &str,
        file: Option<String>,
    ) {
        match native_github::Target::parse(input) {
            Ok(target) => self.start_github(target, revision.into(), base.into(), file),
            Err(error) => self.status = error,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn start_github(
        &mut self,
        target: native_github::Target,
        revision: String,
        base: String,
        file: Option<String>,
    ) {
        self.status = format!("Opening {}…", target.label());
        if self.restoring.is_some() {
            self.queued_github = Some((target, revision, base, file));
            return;
        }
        self.pending = Some(native_github::open(
            target,
            native_github::token(self.session.as_ref()),
            revision,
            base,
        ));
        self.github_file = file;
    }
}

pub(super) fn empty() -> Repository {
    Repository {
        root: PathBuf::new(),
        revision: String::new(),
        baseline: None,
        files: vec![],
        districts: vec![],
    }
}

pub(super) fn load(path: &Path, revision: &str, base: Option<&str>) -> Result<Repository, String> {
    #[cfg(not(target_arch = "wasm32"))]
    let opened = if revision == "WORKTREE" {
        Repository::open_worktree(path)
    } else {
        Repository::open_with_base(path, revision, base)
    };
    #[cfg(target_arch = "wasm32")]
    let opened = Repository::open_with_base(path, revision, base);
    let repo = opened.map_err(|error| format!("Could not open {}\n{error}", path.display()))?;
    if repo.files.is_empty() {
        return Err(format!("{} has no committed files.", repo.root.display()));
    }
    Ok(repo)
}

/// Local folders stay live unless a caller explicitly chooses a frozen revision.
pub(super) fn startup_revision(live: bool, revision: Option<&str>) -> &str {
    if live {
        "WORKTREE"
    } else {
        revision.unwrap_or("WORKTREE")
    }
}

pub(super) fn window_title(set: &WorldSet, repo: &Repository) -> String {
    let name = app_name(set);
    match repo.root.file_name() {
        Some(repository) => format!("{name} · {}", repository.to_string_lossy()),
        None => name.into(),
    }
}

fn app_name(set: &WorldSet) -> &str {
    if cfg!(target_arch = "wasm32") || set.is_library() || set.is_abyss() {
        &set.name
    } else {
        APP_NAME
    }
}

pub(super) fn has_city(repo: Res<Repo>) -> bool {
    !repo.0.files.is_empty()
}

pub(super) fn settings_file() -> Option<PathBuf> {
    if let Some(directory) = std::env::var_os("VIBE_CITY_CONFIG_DIR") {
        return Some(PathBuf::from(directory).join("last-repository.json"));
    }
    settings_directory(std::env::consts::OS, |name| std::env::var_os(name))
        .map(|directory| directory.join("last-repository.json"))
}

fn settings_directory(
    platform: &str,
    get: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    let directory = match platform {
        "windows" => get("APPDATA")
            .map(PathBuf::from)
            .or_else(|| get("USERPROFILE").map(|home| PathBuf::from(home).join("AppData/Roaming"))),
        "macos" => get("HOME").map(|home| PathBuf::from(home).join("Library/Application Support")),
        _ => get("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| get("HOME").map(|home| PathBuf::from(home).join(".config"))),
    }?;
    Some(directory.join("Repo City"))
}

pub(super) fn last_folder() -> Option<PathBuf> {
    serde_json::from_slice(&std::fs::read(settings_file()?).ok()?).ok()
}

fn remember(path: &Path) -> Result<(), String> {
    let file = settings_file().ok_or("Could not locate the settings folder.")?;
    let bytes = serde_json::to_vec(path).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(file.parent().expect("settings directory"))
        .and_then(|()| {
            let temporary = file.with_extension(format!("{}.tmp", std::process::id()));
            std::fs::write(&temporary, bytes)?;
            if let Err(error) = std::fs::rename(&temporary, &file) {
                let _ = std::fs::remove_file(temporary);
                return Err(error);
            }
            Ok(())
        })
        .map_err(|error| format!("Could not remember the repository: {error}"))
}

#[cfg(not(target_arch = "wasm32"))]
type FolderSelection = Mutex<mpsc::Receiver<Option<PathBuf>>>;

#[cfg(target_os = "macos")]
fn choose_folder(current: &Path) -> Result<FolderSelection, String> {
    use block2::RcBlock;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::{NSString, NSURL};

    let main = MainThreadMarker::new().ok_or("Folder picker needs the macOS main thread.")?;
    let application = NSApplication::sharedApplication(main);
    let owner = application
        .mainWindow()
        .or_else(|| application.keyWindow())
        .ok_or("Could not find the repository window.")?;
    let panel = NSOpenPanel::openPanel(main);
    panel.setCanChooseFiles(false);
    panel.setCanChooseDirectories(true);
    panel.setAllowsMultipleSelection(false);
    panel.setPrompt(Some(&NSString::from_str("Open Repository")));
    if let Some(folder) = current.parent().and_then(NSURL::from_file_path) {
        panel.setDirectoryURL(Some(&folder));
    }
    let (send, receive) = mpsc::sync_channel(1);
    let opened = panel.clone();
    let parent = owner.clone();
    panel.beginSheetModalForWindow_completionHandler(
        &parent,
        &RcBlock::new(move |response| {
            let selected = if response == NSModalResponseOK {
                opened.URL().and_then(|url| url.to_file_path())
            } else {
                None
            };
            let _ = send.try_send(selected);
            opened.orderOut(None);
            owner.makeKeyAndOrderFront(None);
        }),
    );
    Ok(Mutex::new(receive))
}

#[cfg(not(target_arch = "wasm32"))]
enum RepositoryView {
    Menu {
        panel: Entity,
    },
    Selector {
        panel: Entity,
        input: Entity,
        results: Entity,
        status: Entity,
        auth: Entity,
    },
}

#[cfg(not(target_arch = "wasm32"))]
impl RepositoryView {
    fn panel(&self) -> Entity {
        match self {
            Self::Selector { panel, .. } | Self::Menu { panel } => *panel,
        }
    }
    fn input(&self) -> Option<Entity> {
        match self {
            Self::Menu { .. } => None,
            Self::Selector { input, .. } => Some(*input),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Component)]
enum PanelAction {
    Close,
    Choose(PickerAction),
    Open,
    SignIn,
    CopyCode,
    SelectRepository,
    ChangeRepository,
    Compare,
    Match(usize),
}

#[cfg(not(target_arch = "wasm32"))]
impl native_panel::Actions<PanelAction> for RepositoryPicker {
    fn activate(&mut self, action: PanelAction) {
        self.action = Some(action);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Component)]
pub(super) struct RevisionList;

#[cfg(not(target_arch = "wasm32"))]
fn selector_row() -> Node {
    Node {
        align_items: AlignItems::Center,
        column_gap: px(8.),
        row_gap: px(6.),
        flex_wrap: FlexWrap::Wrap,
        ..default()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn draw_selector(commands: &mut Commands, choices: &repository_choices::Picker) -> RepositoryView {
    use native_panel::{INK, button, input, panel, text};
    let panel = panel(commands, "Repository", 650.);
    let mut fields = None;
    commands.entity(panel).with_children(|parent| {
        parent.spawn(selector_row()).with_children(|row| {
            if let Some(source) = &choices.source {
                text(row, &source.label(), Color::srgb_u8(229, 246, 246));
                button::<_, RepositoryPicker>(row, "Change…", INK, PanelAction::ChangeRepository);
            } else {
                #[cfg(target_os = "macos")]
                button::<_, RepositoryPicker>(
                    row,
                    "Local folder…",
                    INK,
                    PanelAction::Choose(PickerAction::Folder),
                );
            }
            button::<_, RepositoryPicker>(row, "Close", INK, PanelAction::Close);
        });

        let query = match (&choices.source, choices.editing_base) {
            (None, _) => "Repository URL, PR link or local path",
            (_, true) => "Find the comparison base by branch, tag or commit",
            (_, false) => "Find a branch, tag, commit or PR",
        };
        let field = input(parent, query, "", 0, false);
        let results = parent
            .spawn((
                RevisionList,
                RelativeCursorPosition::default(),
                Node {
                    height: px(218.),
                    min_height: px(85.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(4.),
                    ..default()
                },
            ))
            .id();
        let status = parent
            .spawn((
                Text::new(""),
                native_panel::panel_font(),
                TextColor(Color::srgb_u8(157, 193, 196)),
                Node {
                    height: px(40.),
                    flex_shrink: 0.,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ))
            .id();
        parent
            .spawn(Node {
                flex_wrap: FlexWrap::NoWrap,
                height: px(32.),
                ..selector_row()
            })
            .with_children(|row| {
                if choices.source.is_some() {
                    let selection = if choices.editing_base {
                        "Compare with".to_owned()
                    } else {
                        choices.selected.label.clone()
                    };
                    row.spawn((
                        Text::new(selection),
                        native_panel::panel_font(),
                        TextColor(Color::srgb_u8(229, 246, 246)),
                        Node {
                            flex_grow: 1.,
                            min_width: px(0.),
                            overflow: Overflow::clip(),
                            ..default()
                        },
                        TextLayout {
                            linebreak: bevy::text::LineBreak::NoWrap,
                            ..default()
                        },
                        Pickable::IGNORE,
                    ));
                    if choices.editing_base {
                        button::<_, RepositoryPicker>(row, "Cancel", INK, PanelAction::Compare);
                    } else if choices.can_compare() {
                        let compare = if choices.base.value.is_empty() {
                            "Compare with…".to_owned()
                        } else {
                            format!("Base · {}", choices.base.label)
                        };
                        button::<_, RepositoryPicker>(row, &compare, INK, PanelAction::Compare);
                    }
                    let label = if choices.editing_base {
                        "Set base"
                    } else {
                        "Open city"
                    };
                    let action = button::<_, RepositoryPicker>(row, label, INK, PanelAction::Open);
                    row.commands()
                        .entity(action)
                        .insert(BackgroundColor(Color::srgb_u8(22, 72, 76)));
                } else {
                    button::<_, RepositoryPicker>(
                        row,
                        "Select repository",
                        INK,
                        PanelAction::SelectRepository,
                    );
                }
            });
        let auth = parent
            .spawn(Node {
                min_height: px(29.),
                ..selector_row()
            })
            .id();
        fields = Some((field, results, status, auth));
    });
    let (input, results, status, auth) = fields.expect("repository selector fields");
    RepositoryView::Selector {
        panel,
        input,
        results,
        status,
        auth,
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(super) struct SelectorRender {
    auth: Option<(Entity, String)>,
    status: Option<(Entity, String)>,
    results: Option<(Entity, Vec<repository_choices::Choice>, Option<usize>)>,
}

#[cfg(not(target_arch = "wasm32"))]
fn sync_selector(
    commands: &mut Commands,
    picker: &mut RepositoryPicker,
    inputs: &Query<&EditableText>,
    render: &mut SelectorRender,
) {
    use native_panel::{INK, button, text};
    let Some(RepositoryView::Selector {
        input,
        results,
        status,
        auth,
        ..
    }) = &picker.view
    else {
        return;
    };
    let (input, results, status, auth) = (*input, *results, *status, *auth);
    let input = inputs
        .get(input)
        .ok()
        .map(|input| input.value().to_string())
        .unwrap_or_default();
    let (rows, hint) = picker
        .choices
        .results(&input, || native_github::token(picker.session.as_ref()));
    if picker.choices.rows != rows {
        picker.choices.active = None;
        picker.choices.rows = rows;
    }
    let key = (results, picker.choices.rows.clone(), picker.choices.active);
    if render.results.as_ref() != Some(&key) {
        let mut list = commands.entity(results);
        list.despawn_related::<Children>();
        list.with_children(|children| {
            for (index, option) in key.1.iter().enumerate() {
                let active = Some(index) == key.2;
                let label = if active {
                    format!("› {}", option.label)
                } else {
                    option.label.clone()
                };
                let result = button::<_, RepositoryPicker>(
                    children,
                    &label,
                    if active {
                        INK
                    } else {
                        Color::srgb_u8(193, 216, 217)
                    },
                    PanelAction::Match(index),
                );
                if active {
                    children
                        .commands()
                        .entity(result)
                        .insert(BackgroundColor(Color::srgb_u8(22, 72, 76)));
                }
            }
        });
        let offset = key
            .2
            .map_or(0., |index| index.saturating_sub(4) as f32 * 33.);
        commands
            .entity(results)
            .insert(ScrollPosition(Vec2::new(0., offset)));
        render.results = Some(key);
    }
    let auth_prompt = picker.choices.can_sign_in().then(|| picker.auth_prompt());
    let caption = match &auth_prompt {
        Some(AuthPrompt::SignIn) => "Sign in with GitHub".to_owned(),
        Some(AuthPrompt::Copy(caption) | AuthPrompt::Message(caption)) => caption.clone(),
        None => String::new(),
    };
    let message = if !picker.status.is_empty() {
        picker.status.as_str()
    } else if !picker.auth_message().is_empty() {
        picker.auth_message()
    } else {
        &hint
    };
    let status_key = (status, message.to_owned());
    if render.status.as_ref() != Some(&status_key) {
        commands.entity(status).insert(Text::new(&status_key.1));
        render.status = Some(status_key);
    }
    let key = (auth, caption);
    if render.auth.as_ref() != Some(&key) {
        let mut controls = commands.entity(auth);
        controls.despawn_related::<Children>();
        controls.with_children(|children| match auth_prompt {
            Some(AuthPrompt::Copy(_)) => {
                button::<_, RepositoryPicker>(children, &key.1, INK, PanelAction::CopyCode);
            }
            Some(AuthPrompt::Message(_)) => text(children, &key.1, INK),
            Some(AuthPrompt::SignIn) => {
                button::<_, RepositoryPicker>(children, &key.1, INK, PanelAction::SignIn);
            }
            None => (),
        });
        render.auth = Some(key);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn show_selector(
    commands: &mut Commands,
    picker: &mut RepositoryPicker,
    focus: &mut InputFocus,
    parents: &Query<&ChildOf>,
) {
    close_view(commands, picker, focus, parents);
    let view = draw_selector(commands, &picker.choices);
    if let Some(input) = view.input() {
        focus.set(input, FocusCause::Navigated);
    }
    picker.view = Some(view);
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn spawn(
    commands: &mut Commands,
    font: &TextFont,
    ink: Color,
    images: &mut Assets<Image>,
    brand: Option<(&str, TextFont)>,
) {
    use bevy::{
        asset::RenderAssetUsages,
        image::{CompressedImageFormats, ImageSampler, ImageType},
    };
    let icon = brand.is_none().then(|| {
        Image::from_buffer(
            include_bytes!("../../../../web/assets/apple-touch-icon.png"),
            ImageType::Extension("png"),
            CompressedImageFormats::NONE,
            true,
            ImageSampler::linear(),
            RenderAssetUsages::default(),
        )
        .map(|icon| images.add(icon))
        .expect("project robot icon")
    });
    let (title, wordmark) = brand.unwrap_or_else(|| (APP_NAME, desktop_splash::wordmark_font()));
    commands
        .spawn((
            file_picker::FileButton,
            bevy::ui_widgets::Button,
            bevy::picking::hover::Hovered::default(),
            Node {
                position_type: PositionType::Absolute,
                left: px(24.),
                top: px(16.),
                column_gap: px(8.),
                align_items: AlignItems::Center,
                padding: UiRect::axes(px(8.), px(5.)),
                ..default()
            },
            observe(|_: On<Activate>, mut picker: ResMut<RepositoryPicker>| {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    picker.requested = Some(PickerAction::Menu);
                }
            }),
        ))
        .with_children(|ui| {
            if let Some(icon) = icon {
                ui.spawn((
                    ImageNode::new(icon),
                    Node {
                        width: px(30.),
                        height: px(30.),
                        ..default()
                    },
                    bevy::picking::Pickable::IGNORE,
                ));
            }
            ui.spawn((
                Text::new(title),
                wordmark,
                TextColor(ink),
                bevy::picking::Pickable::IGNORE,
            ));
        });
    commands.spawn((
        RepositoryStatus,
        Text::new(""),
        font.clone(),
        TextColor(ink),
        BackgroundColor(Color::srgba(0.02, 0.04, 0.06, 0.96)),
        Node {
            position_type: PositionType::Absolute,
            left: px(24.),
            top: px(66.),
            max_width: px(470.),
            display: Display::None,
            padding: UiRect::all(px(10.)),
            ..default()
        },
    ));
}

#[cfg(not(target_arch = "wasm32"))]
fn draw_menu(commands: &mut Commands, title: &str) -> RepositoryView {
    let panel = native_panel::panel(commands, title, 390.);
    commands.entity(panel).with_children(|menu| {
        native_panel::button::<_, RepositoryPicker>(
            menu,
            "Repository…",
            native_panel::INK,
            PanelAction::Choose(PickerAction::Revision),
        );
        menu.spawn((
            file_picker::button(
                "Find file  Cmd+P",
                &native_panel::panel_font(),
                native_panel::INK,
                AlignSelf::Stretch,
            ),
            observe(
                |_: On<Activate>,
                 mut files: ResMut<file_picker::FilePicker>,
                 mut picker: ResMut<RepositoryPicker>| {
                    files.open();
                    picker.action = Some(PanelAction::Close);
                },
            ),
        ));
        native_panel::button::<_, RepositoryPicker>(
            menu,
            "×",
            native_panel::INK,
            PanelAction::Close,
        );
    });
    RepositoryView::Menu { panel }
}

pub(super) type CityEntities<'w, 's> = Query<
    'w,
    's,
    (Entity, Has<CityObject>, Option<&'static FileBuilding>),
    Or<(
        With<CityObject>,
        With<Detail>,
        With<listing::ListingSurface>,
        With<city_navigation::RouteVisual>,
        With<physics::Lifetime>,
    )>,
>;

pub(super) fn replace_city(commands: &mut Commands, old_city: &CityEntities, next: Repository) {
    let mut explorer = Explorer::new(next.initial_file());
    if !next.files.is_empty() {
        explorer.open(&next, explorer.selected);
    }
    replace_selection(commands, old_city, next, explorer, None);
    commands.insert_resource(listing::Listing::default());
}

pub(super) fn replace_selection(
    commands: &mut Commands,
    old_city: &CityEntities,
    next: Repository,
    explorer: Explorer,
    refreshed_files: Option<&HashSet<usize>>,
) {
    for (entity, city_object, building) in old_city {
        if refreshed_files.is_none_or(|files| {
            !city_object || building.is_some_and(|building| files.contains(&building.0))
        }) {
            commands.entity(entity).despawn();
        }
    }
    commands.insert_resource(Repo(next));
    commands.insert_resource(explorer);
    commands.insert_resource(city_navigation::Navigation::default());
    commands.insert_resource(file_picker::FilePicker::default());
    commands.insert_resource(Nearest::default());
    commands.insert_resource(city_menu::Menu::default());
}

#[cfg(not(target_arch = "wasm32"))]
fn repository_source(input: &str) -> Result<Source, String> {
    let input = input.trim();
    let path = Path::new(input);
    if path.is_absolute() {
        return Ok(Source::Local(path.to_owned()));
    }
    if let Some(subpath) = input.strip_prefix("~/") {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
        return home
            .map(|home| Source::Local(PathBuf::from(home).join(subpath)))
            .ok_or_else(|| "Enter the full path to the checkout.".into());
    }
    native_github::Target::parse(input)
        .map(Source::GitHub)
        .map_err(|_| "Enter a local path, GitHub repository, or pull request URL.".into())
}

#[cfg(not(target_arch = "wasm32"))]
impl RepositoryPicker {
    fn select_folder(&mut self, path: PathBuf) {
        self.status.clear();
        let token = native_github::token(self.session.as_ref());
        self.choices
            .set_source(Some(Source::Local(path)), None, None, token);
    }

    fn open_selected_revision(&mut self) {
        if let Some(target) = self.choices.pull() {
            self.start_github(target, String::new(), String::new(), None);
            return;
        }
        let revision = self.choices.selected.value.clone();
        let base = self.choices.base.value.clone();
        match self.choices.source.clone() {
            Some(Source::Local(path)) => {
                self.status = "Reading revision…".into();
                self.local = Some(native_github::Job::spawn(move || {
                    load(
                        &path,
                        &revision,
                        (!base.is_empty()).then_some(base.as_str()),
                    )
                }));
            }
            Some(Source::GitHub(target)) => self.start_github(target, revision, base, None),
            None => (),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn close_view(
    commands: &mut Commands,
    picker: &mut RepositoryPicker,
    focus: &mut InputFocus,
    parents: &Query<&ChildOf>,
) {
    if let Some(view) = picker.view.take() {
        native_panel::close(commands, view.panel(), focus, parents);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn open_repository(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mut picker: ResMut<RepositoryPicker>,
    repo: Res<Repo>,
    set: Res<WorldSet>,
    mut windows: Query<(&mut Window, &mut CursorOptions), With<PrimaryWindow>>,
    mut pilot: Query<&mut Pilot>,
    old_city: CityEntities,
    mut status: Query<(&mut Text, &mut Node), With<RepositoryStatus>>,
    mut file_controls: Query<
        &mut Node,
        (With<file_picker::FileControls>, Without<RepositoryStatus>),
    >,
    _main_thread: NonSendMarker,
    live: Res<live_worktree::Live>,
    mut focus: ResMut<InputFocus>,
    (parents, inputs, mut revision_lists, scroll): (
        Query<&ChildOf>,
        Query<&EditableText>,
        Query<(&mut ScrollPosition, &RelativeCursorPosition), With<RevisionList>>,
        Res<AccumulatedMouseScroll>,
    ),
    (mut selector_render, mut clipboard, terminal): (
        Local<SelectorRender>,
        ResMut<Clipboard>,
        Option<Res<terminal::Terminal>>,
    ),
    review: Res<review_notes::Review>,
) {
    let Ok((mut window, mut cursor)) = windows.single_mut() else {
        return;
    };
    if !terminal.as_ref().is_some_and(|terminal| terminal.active)
        && keys.just_pressed(KeyCode::Digit0)
        && keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight])
    {
        picker.requested = Some(PickerAction::Menu);
    }
    let shortcut = !terminal.is_some_and(|terminal| terminal.active)
        && keys.just_pressed(KeyCode::KeyO)
        && keys.any_pressed([KeyCode::SuperLeft, KeyCode::SuperRight]);
    let was_blocked = picker.view.is_some() || picker.folder.is_some();
    let mut opened = false;
    if let Some(result) = picker.restoring.as_ref().and_then(native_github::Job::take) {
        picker.restoring = None;
        picker.session = result.ok().flatten();
        if let Some((target, revision, base, file)) = picker.queued_github.take() {
            picker.start_github(target, revision, base, file);
        }
    }

    if let Ok((mut position, hover)) = revision_lists.single_mut()
        && hover.cursor_over()
        && scroll.delta.y != 0.
    {
        position.y = (position.y - scroll.delta.y * 12.).max(0.);
    }
    if let Some(result) = picker.comments.as_ref().and_then(native_github::Job::take) {
        picker.comments = None;
        commands.insert_resource(native_github::PullComments::Loaded(result));
    }
    if let Some(result) = picker.pending.as_ref().and_then(native_github::Job::take) {
        picker.pending = None;
        match result {
            Ok(snapshot) => {
                let next = snapshot.repository;
                let requested = picker
                    .github_file
                    .take()
                    .and_then(|path| next.files.iter().position(|file| file.path == path));
                let selected = requested.unwrap_or_else(|| next.initial_file());
                let mut explorer = Explorer::new(selected);
                explorer.resume_on_open = requested.is_none();
                explorer.open(&next, selected);
                window.title = format!("{} · {}", app_name(&set), snapshot.target.label());
                picker.comments = native_github::pull_comments(
                    &snapshot.target,
                    &next,
                    native_github::token(picker.session.as_ref()),
                );
                if picker.comments.is_some() {
                    commands.insert_resource(native_github::PullComments::Loading);
                } else {
                    commands.remove_resource::<native_github::PullComments>();
                }
                picker.github = Some(snapshot.target);
                picker.status.clear();
                if matches!(picker.view, Some(RepositoryView::Selector { .. })) {
                    close_view(&mut commands, &mut picker, &mut focus, &parents);
                }
                replace_selection(&mut commands, &old_city, next, explorer, None);
                commands.insert_resource(listing::Listing::default());
                opened = true;
            }
            Err(error) => picker.status = error,
        }
    }
    if let Some(result) = picker.local.as_ref().and_then(native_github::Job::take) {
        picker.local = None;
        match result {
            Ok(next) => {
                picker.comments = None;
                commands.remove_resource::<native_github::PullComments>();
                picker.github = None;
                window.title = window_title(&set, &next);
                picker.status = remember(&next.root).err().unwrap_or_default();
                replace_city(&mut commands, &old_city, next);
                if matches!(picker.view, Some(RepositoryView::Selector { .. })) {
                    close_view(&mut commands, &mut picker, &mut focus, &parents);
                }
                opened = true;
            }
            Err(error) => picker.status = error,
        }
    }
    if let Some(result) = picker.folder.as_ref().and_then(|receive| {
        match receive.lock().expect("folder picker receiver").try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(None),
        }
    }) {
        picker.folder = None;
        if let Some(path) = result {
            picker.select_folder(path);
            show_selector(&mut commands, &mut picker, &mut focus, &parents);
        } else {
            show_selector(&mut commands, &mut picker, &mut focus, &parents);
        }
    }
    if let Some(result) = picker.device.as_ref().and_then(native_github::Job::take) {
        picker.device = None;
        match result {
            Ok(code) => {
                picker.sign_in_code = Some(code.user_code.clone());
                picker.code_copied = false;
                picker.auth_error = native_github::browser_sign_in().err().unwrap_or_default();
                picker.login = Some(native_github::finish_sign_in(code));
            }
            Err(error) => picker.auth_error = error,
        }
    }
    if let Some(result) = picker.login.as_ref().and_then(native_github::Job::take) {
        picker.login = None;
        picker.sign_in_code = None;
        match result {
            Ok(session) => {
                if let Some(token) = native_github::token(Some(&session)) {
                    picker.choices.load_library(&session.login, token.clone());
                    picker.choices.load_remote_choices(Some(token));
                }
                picker.session = Some(session);
                picker.auth_error.clear();
            }
            Err(error) => picker.auth_error = error,
        }
    }
    let selector = matches!(picker.view, Some(RepositoryView::Selector { .. }));
    let selector_input_focused =
        selector && picker.view.as_ref().and_then(RepositoryView::input) == focus.get();
    if selector_input_focused {
        if keys.just_pressed(KeyCode::ArrowDown) {
            picker.choices.step(true);
        } else if keys.just_pressed(KeyCode::ArrowUp) {
            picker.choices.step(false);
        }
    }
    let panel_action = picker.action.take().or_else(|| {
        if picker.view.is_none() {
            None
        } else if keys.just_pressed(KeyCode::Escape) {
            Some(if selector && picker.choices.editing_base {
                PanelAction::Compare
            } else {
                PanelAction::Close
            })
        } else if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
            if selector_input_focused {
                Some(if let Some(index) = picker.choices.active {
                    PanelAction::Match(index)
                } else if picker.choices.source.is_none() {
                    PanelAction::SelectRepository
                } else {
                    PanelAction::Open
                })
            } else {
                None
            }
        } else {
            None
        }
    });
    if let Some(action) = panel_action
        && ((picker.pending.is_none() && picker.local.is_none())
            || matches!(action, PanelAction::Close | PanelAction::CopyCode))
        && let Some(view) = picker.view.as_ref()
    {
        let input = view
            .input()
            .and_then(|input| inputs.get(input).ok())
            .map(|input| input.value().to_string())
            .unwrap_or_default();
        match action {
            PanelAction::SignIn if selector => picker.request_sign_in(),
            PanelAction::CopyCode if selector => picker.copy_code(&mut clipboard),
            PanelAction::SelectRepository | PanelAction::Match(_) if selector => {
                let choice = match action {
                    PanelAction::Match(index) => picker.choices.rows.get(index).cloned(),
                    _ => None,
                };
                if picker.choices.source.is_none() {
                    let value = choice
                        .as_ref()
                        .map_or(input.as_str(), |choice| &choice.value);
                    match repository_source(value) {
                        Ok(source) => {
                            let token = native_github::token(picker.session.as_ref());
                            picker.choices.set_source(Some(source), None, None, token);
                            picker.status.clear();
                            show_selector(&mut commands, &mut picker, &mut focus, &parents);
                        }
                        Err(error) => picker.status = error,
                    }
                } else if let Some(choice) = choice {
                    picker.choices.select(choice);
                    picker.status.clear();
                    show_selector(&mut commands, &mut picker, &mut focus, &parents);
                }
            }
            PanelAction::ChangeRepository if selector => {
                picker.status.clear();
                picker.choices.set_source(None, None, None, None);
                show_selector(&mut commands, &mut picker, &mut focus, &parents);
            }
            PanelAction::Compare if selector => {
                picker.status.clear();
                let editing = &mut picker.choices.editing_base;
                *editing = !*editing;
                picker.choices.reset_rows();
                show_selector(&mut commands, &mut picker, &mut focus, &parents);
            }
            PanelAction::Open if selector => {
                if picker.choices.source.is_some() {
                    let typed = picker.choices.typed_choice(&input);
                    if !input.trim().is_empty() && typed.is_none() {
                        picker.status =
                            "Enter a branch, tag, commit, or valid PR number or URL.".into();
                    } else if picker.choices.editing_base {
                        if let Some(base) = typed {
                            picker.choices.select(base);
                            picker.status.clear();
                            show_selector(&mut commands, &mut picker, &mut focus, &parents);
                        } else {
                            picker.status = "Choose or enter a comparison base.".into();
                        }
                    } else {
                        if let Some(revision) = typed {
                            picker.choices.select(revision);
                        }
                        picker.open_selected_revision();
                    }
                }
            }
            PanelAction::Choose(action) => {
                close_view(&mut commands, &mut picker, &mut focus, &parents);
                picker.requested = Some(action);
            }
            PanelAction::Close => close_view(&mut commands, &mut picker, &mut focus, &parents),
            _ => {}
        }
    }
    if window.focused && shortcut && picker.view.is_none() {
        picker.requested = Some(PickerAction::Revision);
    }
    if !opened
        && picker.folder.is_none()
        && picker.view.is_none()
        && picker.pending.is_none()
        && picker.local.is_none()
        && !review.blocked
        && let Some(action) = picker.requested.take()
    {
        if let Ok(mut pilot) = pilot.single_mut() {
            pilot.captured = false;
            pilot.firing = false;
            pilot.shot = false;
            pilot.fire_ready = false;
        }
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
        picker.status.clear();
        match action {
            PickerAction::Menu => {
                picker.view = Some(draw_menu(&mut commands, app_name(&set)));
            }
            #[cfg(target_os = "macos")]
            PickerAction::Folder => match choose_folder(&repo.0.root) {
                Ok(folder) => picker.folder = Some(folder),
                Err(error) => {
                    picker.status = error;
                    show_selector(&mut commands, &mut picker, &mut focus, &parents);
                }
            },
            PickerAction::Revision => {
                let token = native_github::token(picker.session.as_ref());
                if let Some(session) = &picker.session
                    && let Some(token) = token.clone()
                {
                    let login = session.login.clone();
                    picker.choices.load_library(&login, token);
                }
                let source = if let Some(target) = &picker.github {
                    Some(Source::GitHub(target.clone()))
                } else if repo.0.files.is_empty() {
                    None
                } else {
                    Some(Source::Local(repo.0.root.clone()))
                };
                let revision = if repo.0.is_worktree() {
                    "WORKTREE"
                } else {
                    repo.0.revision.as_str()
                };
                picker.choices.set_source(
                    source,
                    (!revision.is_empty()).then_some(revision),
                    repo.0.baseline.as_deref(),
                    token,
                );
                show_selector(&mut commands, &mut picker, &mut focus, &parents);
            }
        }
    }
    sync_selector(&mut commands, &mut picker, &inputs, &mut selector_render);
    picker.blocked = was_blocked || picker.view.is_some() || picker.folder.is_some();
    let has_city = !repo.0.files.is_empty() || opened;
    for mut node in &mut file_controls {
        let display = if has_city {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    if let Ok((mut text, mut node)) = status.single_mut() {
        let message = if picker.view.is_none() && !picker.status.is_empty() {
            picker.status.as_str()
        } else if repo.0.files.is_empty() && !opened {
            "Choose a repository to explore."
        } else {
            ""
        };
        #[cfg(not(target_arch = "wasm32"))]
        let message = if message.is_empty() && repo.0.is_worktree() {
            live.status()
        } else {
            message
        };
        if text.0 != message {
            text.0 = message.into();
        }
        let display = if message.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_startup_is_live_unless_a_revision_is_explicitly_selected() {
        assert_eq!(startup_revision(false, None), "WORKTREE");
        assert_eq!(startup_revision(false, Some("HEAD")), "HEAD");
        assert_eq!(startup_revision(false, Some("v1")), "v1");
        assert_eq!(startup_revision(true, Some("HEAD")), "WORKTREE");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn historical_pull_requests_allow_publication_but_plain_repositories_do_not() {
        let mut picker = RepositoryPicker::new(String::new());
        picker.github = native_github::Target::parse("https://github.com/owner/repo/pull/7").ok();
        assert!(picker.can_publish());
        picker.github = native_github::Target::parse("https://github.com/owner/repo").ok();
        assert!(!picker.can_publish());
    }

    #[test]
    fn windows_settings_use_roaming_app_data_without_home() {
        let directory = settings_directory("windows", |name| {
            (name == "APPDATA").then(|| "C:/Users/reviewer/AppData/Roaming".into())
        });
        assert_eq!(
            directory,
            Some(PathBuf::from("C:/Users/reviewer/AppData/Roaming/Repo City"))
        );
    }

    #[test]
    fn linux_settings_accept_xdg_without_home() {
        let directory = settings_directory("linux", |name| {
            (name == "XDG_CONFIG_HOME").then(|| "/reviewer/config".into())
        });
        assert_eq!(directory, Some(PathBuf::from("/reviewer/config/Repo City")));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn choosing_a_native_folder_opens_its_saved_worktree() {
        use std::{process::Command, time::Duration};

        let root = std::env::temp_dir().join(format!("repo-city-folder-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        struct Fixture(PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let fixture = Fixture(root);
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .current_dir(&fixture.0)
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=/dev/null",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&["init", "-q"]);
        std::fs::write(fixture.0.join("source.rs"), "committed\n").unwrap();
        git(&["add", "source.rs"]);
        git(&["commit", "-qm", "initial"]);
        std::fs::write(fixture.0.join("source.rs"), "saved locally\n").unwrap();

        let (send, receive) = mpsc::channel();
        send.send(Some(fixture.0.clone())).unwrap();
        let mut picker = RepositoryPicker::new(String::new());
        picker.folder = Some(std::sync::Mutex::new(receive));
        let mut app = App::new();
        app.insert_resource(picker)
            .insert_resource(Repo(empty()))
            .insert_resource(WorldSet::load(None).unwrap())
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<InputFocus>()
            .init_resource::<AccumulatedMouseScroll>()
            .init_resource::<Clipboard>()
            .init_resource::<review_notes::Review>()
            .init_resource::<live_worktree::Live>()
            .add_systems(Update, open_repository);
        app.world_mut()
            .spawn((Window::default(), CursorOptions::default(), PrimaryWindow));
        app.update();
        {
            let mut picker = app.world_mut().resource_mut::<RepositoryPicker>();
            assert!(matches!(picker.view, Some(RepositoryView::Selector { .. })));
            assert_eq!(picker.choices.selected.label, "Live worktree");
            picker.action = Some(PanelAction::Open);
        }
        app.update();
        let picker = app.world().resource::<RepositoryPicker>();
        let job = picker.local.as_ref().expect("folder should start opening");
        let opened = (0..300)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(10));
                job.take()
            })
            .expect("folder snapshot result")
            .unwrap();
        assert!(opened.is_worktree());
        assert_eq!(opened.source(0, false).unwrap(), "saved locally\n");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn repository_menu_reopens_the_same_selector_for_local_and_github_cities() {
        use bevy::ecs::system::RunSystemOnce;
        let mut app = App::new();
        app.insert_resource(RepositoryPicker::new(String::new()))
            .insert_resource(Repo(empty()))
            .insert_resource(WorldSet::load(None).unwrap())
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<InputFocus>()
            .init_resource::<AccumulatedMouseScroll>()
            .init_resource::<Clipboard>()
            .init_resource::<review_notes::Review>()
            .init_resource::<live_worktree::Live>()
            .add_systems(Update, open_repository);
        app.world_mut()
            .spawn((Window::default(), CursorOptions::default(), PrimaryWindow));
        app.world_mut()
            .resource_mut::<Repo>()
            .0
            .files
            .push(repo_world::File {
                path: "src/main.rs".into(),
                before: None,
                after: None,
                change: repo_world::Change::Unchanged,
                position: [0., 0.],
            });
        // Given the menu still contributes to the shared input blocker this frame.
        app.world_mut()
            .resource_mut::<review_notes::Review>()
            .blocked = true;
        app.world_mut()
            .run_system_once(
                |mut commands: Commands, mut picker: ResMut<RepositoryPicker>| {
                    picker.view = Some(draw_menu(&mut commands, APP_NAME));
                    picker.action = Some(PanelAction::Choose(PickerAction::Revision));
                },
            )
            .unwrap();
        // When a menu choice closes the menu, keep its request until controls unblock.
        app.update();
        assert!(matches!(
            app.world().resource::<RepositoryPicker>().requested,
            Some(PickerAction::Revision)
        ));
        app.world_mut()
            .resource_mut::<review_notes::Review>()
            .blocked = false;
        app.update();
        // Then the selector opens with the local checkout as its source.
        {
            let mut picker = app.world_mut().resource_mut::<RepositoryPicker>();
            assert!(picker.requested.is_none());
            assert!(matches!(picker.view, Some(RepositoryView::Selector { .. })));
            assert!(matches!(
                picker.choices.source,
                Some(repository_choices::Source::Local(_))
            ));
            picker.action = Some(PanelAction::Close);
            picker.github =
                native_github::Target::parse("https://github.com/example/city/pull/456").ok();
            picker.requested = Some(PickerAction::Revision);
        }
        app.update();
        // The same chooser starts on the active PR when the city came from GitHub.
        let picker = app.world().resource::<RepositoryPicker>();
        assert!(matches!(picker.view, Some(RepositoryView::Selector { .. })));
        assert!(matches!(
            picker.choices.source,
            Some(repository_choices::Source::GitHub(_))
        ));
        assert!(
            picker
                .choices
                .pull()
                .is_some_and(|target| target.label() == "example/city#456")
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn single_repository_input_accepts_a_path_or_github_pr() {
        let local = std::env::temp_dir();
        assert_eq!(
            repository_source(local.to_str().unwrap()).unwrap(),
            Source::Local(local)
        );
        let source = repository_source("https://github.com/example/city/pull/456").unwrap();
        assert!(matches!(source, Source::GitHub(target) if target.label() == "example/city#456"));
        assert!(repository_source("").is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn github_picker_updates_matches_as_you_type_and_enter_selects_the_highlighted_repository() {
        let mut app = App::new();
        let mut picker = RepositoryPicker::new(String::new());
        picker.smoke_open();
        app.insert_resource(picker)
            .insert_resource(Repo(empty()))
            .insert_resource(WorldSet::load(None).unwrap())
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<InputFocus>()
            .init_resource::<AccumulatedMouseScroll>()
            .init_resource::<Clipboard>()
            .init_resource::<review_notes::Review>()
            .init_resource::<live_worktree::Live>()
            .add_systems(Update, open_repository);
        app.world_mut()
            .spawn((Window::default(), CursorOptions::default(), PrimaryWindow));
        app.update();
        app.update();
        let picker = app.world().resource::<RepositoryPicker>();
        assert_eq!(picker.choices.rows.len(), 2);
        let field = picker.view.as_ref().unwrap().input().unwrap();
        app.world_mut()
            .get_mut::<EditableText>(field)
            .unwrap()
            .editor_mut()
            .set_text("demo привет");
        app.update();
        let picker = app.world().resource::<RepositoryPicker>();
        assert_eq!(picker.choices.rows.len(), 1);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::ArrowDown);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset_all();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Enter);
        app.update();
        let picker = app.world().resource::<RepositoryPicker>();
        assert_eq!(
            picker.choices.source.as_ref().unwrap().label(),
            "example/demo"
        );
        assert!(picker.pending.is_none());
    }

    #[test]
    fn absent_folder_is_rejected_with_its_path() {
        let path = std::env::temp_dir().join(format!("repo-city-missing-{}", std::process::id()));
        let result = load(&path, "HEAD", None).unwrap_err();
        assert!(result.contains(&path.display().to_string()));
    }
}
