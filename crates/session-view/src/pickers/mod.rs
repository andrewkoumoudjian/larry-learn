//! The composer's agent, model and effort. Desktop reference: `DialogSelectModel`
//! (`providers/models/select-dialog.tsx`, [`dialog`]), ComposerEditorSelect and
//! `providers/models/selection.tsx`, with its model search in
//! `providers/models/search.ts` ([`search`]). A session runs with what the
//! server last said (`session.agent`, `session.model`); a pick is remembered per session and
//! rides on its next prompt, which switches the session first (`Server::send`). Once the server
//! says it runs with the pick, the memory goes, as Desktop's `reconcile` does.
//!
//! The state is [`Pickers`]; a host implements [`PickerHost`] for the session it shows, mounts
//! [`view::layer`] over its window and calls [`hover::poll`] each frame.

mod agents;
mod cache;
pub mod choices;
pub mod dialog;
pub mod drawer;
pub mod effort;
pub mod flyout;
pub mod go_meter;
mod host;
pub mod hover;
pub mod manage;
pub use opencode_ui::provider_mark as mark;
pub mod menu;
pub mod prefs;
pub mod speed;
pub use opencode_search::model_search as search;
pub mod view;
mod worlds;
pub mod workspace;

use std::collections::{HashMap, HashSet};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

pub use opencode_kit::model::{AttachmentInput, Model};
use opencode_kit::model::{ModelRef, capitalize};
use rune::{TextEdit, Tracked};
use serde_json::Value;

use crate::popover::Highlight;

pub use choices::{Choice, DRAFT};
pub use effort::Effort;
pub use flyout::EffortFlyout;
pub use go_meter::{GoMeterStatus, GoRow, GoUsage, GoWindow, GoWindowKind};
pub use host::PickerHost;
pub use hover::ModelHover;
pub use prefs::ModelPrefs;
pub use workspace::{CONSOLE_INTEGRATION, WorkspaceAccount, WorkspaceHeaderInfo, WorkspaceRole};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Agent, Model, Effort, Speed, Project }

/// Where the agent picker's rows came from (`/api/agent`, `docs/larry/BACKEND_SEAM.md` §3.3, §7).
///
/// The two worlds answer it differently — an OpenCode server names its agents, an ACP agent names
/// its `configOptions` mode choices or its `availableModes`, and often neither — so Larry's own
/// pedagogical modes fill the picker when the world names none. The source says which, because a
/// seeded row is Larry's and not a provider mode: it rides as the prompt's preamble (§7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentSource {
    /// The world named them: OpenCode's agents, a config option's `mode` choices, or the agent's
    /// own `availableModes`.
    #[default]
    World,
    /// Larry's pedagogical modes (`larry-pedagogy`), seeded here because the world named none.
    Pedagogy,
}

pub const ADD_PROJECT_KEY: &str = "+add";

/// The model list's buttons beside its search (`select-dialog.tsx:1010-1034`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelAction {
    /// `+`: Connect an integration.
    Connect,
    /// The sliders: Manage models.
    Manage,
}

impl ModelAction {
    pub fn label(self) -> &'static str {
        match self { Self::Connect => opencode_i18n::t!("command.provider.connect"), Self::Manage => opencode_i18n::t!("dialog.model.manage") }
    }
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self { Self::Agent => "agent", Self::Model => "model", Self::Effort => "effort", Self::Speed => "speed", Self::Project => "project" }
    }

    /// Its trigger's and menu's name: Choose model, Choose agent, Choose model variant, Choose model speed.
    pub fn choose_label(self) -> &'static str {
        match self {
            Self::Agent => opencode_i18n::t!("ui.promptInput.chooseAgent"),
            Self::Model => opencode_i18n::t!("ui.promptInput.chooseModel"),
            Self::Effort => opencode_i18n::t!("ui.promptInput.chooseVariant"),
            Self::Speed => opencode_i18n::t!("ui.promptInput.chooseSpeed"),
            Self::Project => opencode_i18n::t!("session.new.project.trigger.tooltip"),
        }
    }
}

/// Normalizes a model variant (`""` and `"default"` both mean no variant chosen).
pub fn normalized_variant(variant: &str) -> &str {
    if variant == "default" { "" } else { variant }
}

/// A model as the value id the ACP world takes: `provider:id`, and `:variant` when an effort is
/// chosen (`docs/larry/BACKEND_SEAM.md` §4 WP-D risk 2). `worlds::value_parts` splits it back, so a
/// `ModelRef` goes out and comes back the same.
pub fn value_id(model: &ModelRef) -> String {
    let variant = normalized_variant(&model.variant);
    if variant.is_empty() {
        format!("{}:{}", model.provider, model.id)
    } else {
        format!("{}:{}:{variant}", model.provider, model.id)
    }
}

/// Whether two model refs name the same provider, model id, and effort variant
/// (`packages/core/src/session/session.ts` `switchModel`: `variant ?? "default"`).
pub fn same_model(a: &ModelRef, b: &ModelRef) -> bool {
    a.id == b.id && a.provider == b.provider && normalized_variant(&a.variant) == normalized_variant(&b.variant)
}

/// An agent and its model. `effort` says whether the model's `variant` was chosen or is the one
/// the model inherits.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection { pub model: ModelRef, pub agent: String, pub effort: Effort }

/// Picks by session ("draft" for a new one), each installed as its own edit: picking again
/// starts a new one even when it revisits the same model and effort, so a send can release the
/// edit it carried and leave a later pick, or the same pick again, alone.
#[derive(Default)]
pub struct Selections(HashMap<String, Arc<Selection>>);

impl Selections {
    pub fn insert(&mut self, scope: String, pick: Selection) {
        self.0.insert(scope, Arc::new(pick));
    }

    pub fn get(&self, scope: &str) -> Option<&Selection> {
        self.0.get(scope).map(Arc::as_ref)
    }

    pub fn remove(&mut self, scope: &str) {
        self.0.remove(scope);
    }

    /// The edit a prompt carries, for its admission to release: only when the prompt names the
    /// agent or model this session's pick holds. A pick that chose no effort holds its model at
    /// whichever effort the prompt went out with.
    pub fn submitted(&self, scope: &str, agent: Option<&str>, model: Option<&ModelRef>) -> Option<Arc<Selection>> {
        let pick = self.0.get(scope)?;
        let holds = |m: &ModelRef| {
            m.id == pick.model.id
                && m.provider == pick.model.provider
                && (pick.effort == Effort::Inherited || normalized_variant(&m.variant) == normalized_variant(&pick.model.variant))
        };
        ((agent.is_some() || model.is_some())
            && agent.is_none_or(|a| a == pick.agent)
            && model.is_none_or(holds))
            .then(|| Arc::clone(pick))
    }

    /// The edit `edit` is still the one held: the server runs with it, so it goes and the
    /// session follows changes made elsewhere. A later pick stays, even one that chose the same
    /// model again.
    pub fn admitted(&mut self, scope: &str, edit: &Arc<Selection>) -> bool {
        if !self.0.get(scope).is_some_and(|held| Arc::ptr_eq(held, edit)) {
            return false;
        }
        self.0.remove(scope);
        true
    }
}

#[derive(Clone, Default)]
pub struct Item {
    pub key: String,
    pub label: String,
    /// The group's identity, which keeps its rows under one header: a provider's id, or
    /// Favorites and Recent.
    pub group: String,
    /// What the header says where that differs from the identity: a provider's name.
    pub heading: String,
    /// Faint after the label: a model's provider in Favorites and Recent.
    pub note: String,
    pub free: bool,
    pub latest: bool,
    /// Whether this row's section heads or follows inside the Console OpenCode group (`opencode#66848`).
    pub workspace: Option<WorkspaceRole>,
}

impl Item {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Item {
        Item { key: key.into(), label: label.into(), ..Item::default() }
    }
}

/// The agent picker's rows, where a build names its own agents instead of taking the world's
/// `/api/agent` list (`PickerHost::picker_agents`).
///
/// Larry's seven pedagogical modes are the only agents its picker offers, so a provider's
/// `build`/`plan` — a catalog that names them, a pick saved by the opencode path, a fixture's —
/// never shows and never goes out as one (`servers::mode_agent`, `docs/larry/BACKEND_SEAM.md` §7).
#[derive(Clone, Default)]
pub struct Agents {
    pub rows: Vec<Item>,
    /// The agent a session with no pick of its own runs as: Learn, for Larry.
    pub default: String,
}

pub const FAVORITES: &str = "Favorites";
pub const RECENT: &str = "Recent";
pub const FREE: &str = "Free";

/// Server-scoped picker catalog (models, providers, integrations, limits, pricing, config, and
/// agents). Stored inside its own [`Tracked`] cell on [`Pickers`] so per-server checkout swaps
/// trade whole cells with `std::mem::swap` without bumping window-scoped UI state or itself.
#[derive(Default)]
pub struct PickerCatalog {
    pub models: Vec<Model>,
    /// Provider names by id from the server's `/api/provider` (`console-openai-test` is
    /// "Anomaly / RITB"): what a model's group header says, and what a search matches.
    pub providers: HashMap<String, String>,
    /// `/api/provider`'s ids in its order: the connected providers (`global-sync/utils.ts`
    /// `normalizeProviderList`).
    pub provider_order: Vec<String>,
    /// Each provider's `integrationID` from `/api/provider`, used to group Console workspace
    /// providers together (`providers/catalog/console.ts` `consoleProviderGroup`).
    pub provider_integrations: HashMap<String, String>,
    /// The `model` the config names (`/api/config`, `configured.ts`).
    pub configured: Option<ModelRef>,
    /// Context windows in tokens by `provider:id`, from the fixture or the server's `/api/model`.
    pub limits: HashMap<String, u64>,
    /// Input token prices per 1M tokens by `provider:id` (`model.cost.input`, `usage/limits.ts`, `opencode#66845`).
    pub input_costs: HashMap<String, f64>,
    /// The `provider:id` of models whose tokens cost money (any `cost` tier above 0).
    pub paid: HashSet<String>,
    pub agents: Vec<String>,
    /// Each agent's or mode's own name where the world names it (`/api/agent`'s `name`, ACP's
    /// `SessionMode.name`), which is what its row and the composer show.
    pub agent_labels: HashMap<String, String>,
    /// The one line under an agent's row (`SessionMode.description`).
    pub agent_notes: HashMap<String, String>,
    /// Whether [`Self::agents`] is the world's own list or Larry's pedagogical modes seeded for an
    /// agent that named none.
    pub agent_source: AgentSource,
    /// Each agent's configured model (`/api/agent`'s `model`), which it switches to when picked.
    pub agent_models: HashMap<String, ModelRef>,
    /// Per-server bounded LRU of pre-parsed catalog slices keyed by `content_id`.
    pub(crate) cache: cache::ParsedCache,
}

impl PickerCatalog {
    /// What agent `id`'s row and the composer call it: its own name where the world named one
    /// (`SessionMode.name`, `/api/agent`'s `name`), else its id as Desktop capitalizes an id
    /// (`packages/app/src/providers/models/select-dialog.tsx`).
    pub fn agent_label(&self, id: &str) -> String {
        self.agent_labels.get(id).cloned().unwrap_or_else(|| capitalize(id))
    }

    /// Agent `id`'s row: its name, and under it the line its world gave it — a mode's description,
    /// which is what tells Learn from Review.
    pub fn agent_item(&self, id: &str) -> Item {
        let mut item = Item::new(id, self.agent_label(id));
        item.note = self.agent_notes.get(id).cloned().unwrap_or_default();
        item
    }

    /// Every agent's row, in the order its world listed them.
    pub fn agent_items(&self) -> Vec<Item> {
        self.agents.iter().map(|id| self.agent_item(id)).collect()
    }

    /// Whether the world itself named these agents. Larry's pedagogical modes are seeded only
    /// because it named none, so they are not agents a session can be asked to run as: a pick of
    /// one stays in the composer instead of riding the next prompt (`docs/larry/BACKEND_SEAM.md`
    /// §7 — where a mode is Larry's, it arrives as the agent's own `availableModes`, so it does
    /// ride).
    pub fn agent_named(&self) -> bool {
        self.agent_source == AgentSource::World && !self.agents.is_empty()
    }
}

/// Window-scoped composer picker UI state (open overlay, search, highlight, picks, hover, prefs).
#[derive(Default)]
pub struct PickersState {
    /// Open popover menu from the model picker's OpenCode header (Account switcher or Go usage).
    pub header_menu: workspace::HeaderMenu,
    /// Explicit state machine for the open overlay (`Closed | Model | Menu`).
    pub menu: menu::State,
    pub search: TextEdit,
    pub(crate) active: Highlight,
    /// Picks by session id ("draft" for a new session), until the server runs with them.
    pub selections: Selections,
    /// Last model this client asked the server to switch each session to, until a matching
    /// `session.model.selected` echoes it (`packages/app/src/composer/submit.ts` `switched`).
    pub(crate) last_switched: HashMap<String, ModelRef>,
    /// The model each agent last had, by session ("draft" for a new one) then agent, so
    /// switching back to an agent brings its model back ([`choices`]).
    pub(crate) choices: HashMap<String, HashMap<String, Choice>>,

    /// Efforts chosen with ← → on a model's row in the open list, which picking it applies
    /// (Desktop's staged variant). Opening the list clears them.
    pub(crate) staged: HashMap<String, String>,
    /// The lit model's efforts beside its row: when they open on hover, and which option the
    /// pointer lights in them.
    pub hover: hover::Hover,
    pub prefs: ModelPrefs,
    /// Manage models, while it's open.
    pub manage: Option<manage::Manage>,
    manage_scratch: TextEdit,
    /// Whether the pointer is currently over the composer box (used to reveal the default effort
    /// chip without lighting on prompt keyboard focus, `editor.css:87`).
    pub composer_hovered: bool,
}

/// Per-server [`PickerCatalog`] and window-scoped [`PickersState`], split into two [`Tracked`]
/// cells so per-server checkout swaps trade [`Self::catalog`] with `std::mem::swap` without
/// bumping window-scoped picker UI state or itself.
#[derive(Default)]
pub struct Pickers {
    /// Server-scoped catalog swapped whole-cell across server checkouts.
    pub catalog: Tracked<PickerCatalog>,
    state: Tracked<PickersState>,
}

impl Deref for Pickers {
    type Target = PickersState;
    #[inline]
    fn deref(&self) -> &PickersState {
        &self.state
    }
}

impl DerefMut for Pickers {
    #[inline]
    fn deref_mut(&mut self) -> &mut PickersState {
        &mut self.state
    }
}

fn wall_ms() -> i64 {
    // session-view does not depend on opencode-platform; rune::time::SystemTime is wasm32-safe for model release age checks.
    #[allow(clippy::disallowed_methods)]
    rune::time::SystemTime::now().duration_since(rune::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl Pickers {
    /// Reads the server-scoped catalog without subscribing the enclosing `rune::region`.
    #[inline]
    pub fn catalog_untracked(&self) -> &PickerCatalog {
        Tracked::untracked(&self.catalog)
    }

    /// Records that this client sent `switchModel` for `session` to `model`
    /// (`packages/app/src/composer/submit.ts` `switched`).
    pub fn note_switched(&mut self, session: &str, model: ModelRef) {
        self.last_switched.insert(session.to_owned(), model);
    }

    /// Clears `last_switched` for `session` once the server echoes that same model.
    pub fn confirm_switched(&mut self, session: &str, model: &ModelRef) {
        if self.last_switched.get(session).is_some_and(|last| same_model(last, model)) {
            self.last_switched.remove(session);
        }
    }

    /// Resolves `pick` with its model's inherited effort when none was explicitly chosen.
    pub fn resolve_selection(&self, mut pick: Selection, draft: bool) -> Selection {
        if pick.effort == Effort::Inherited {
            pick.model.variant = self.inherited_effort(&pick.agent, &pick.model.key(), draft);
        }
        pick
    }

    /// A session need not name its agent, so a pick and the server's confirmation compare
    /// through the same default (`packages/app/src/providers/models/selection.tsx:425-430`,
    /// `packages/app/src/providers/models/agent.ts:5-7`). The server puts the configured
    /// `default_agent` first in `/api/agent` (`packages/core/src/agent.ts:53-70`), falling back
    /// to `build` and then the first selectable primary agent; when the agent picker is hidden,
    /// `build` is preferred when available.
    pub fn effective_agent<'a>(&'a self, agent: &'a str, show_agent: bool) -> &'a str {
        if !agent.is_empty() {
            return agent;
        }
        let cat = &*self.catalog;
        if !show_agent && cat.agents.iter().any(|a| a == "build") {
            return "build";
        }
        cat.agents.first().map_or("build", String::as_str)
    }

    pub(crate) fn manage_search_mut(&mut self) -> &mut TextEdit {
        let st = &mut *self.state;
        match &mut st.manage {
            Some(m) => &mut m.search,
            None => &mut st.manage_scratch,
        }
    }

    /// Which picker overlay is currently open (`None` when `State::Closed`).
    pub fn open(&self) -> Option<Kind> {
        self.menu.kind()
    }

    pub fn load(&mut self, fixture: &Value) {
        {
            let cat = &mut *self.catalog;
            cat.cache = cache::ParsedCache::default();
            cat.models = fixture["models"].as_array().into_iter().flatten().map(|v| {
                let s = |key: &str| v[key].as_str().unwrap_or("").to_owned();
                Model { key: format!("{}:{}", s("provider"), s("id")), id: s("id"), provider: s("provider"),
                    group: s("group"), name: s("name"), variants: v["variants"].as_array().into_iter().flatten()
                        .filter_map(Value::as_str).map(str::to_owned).collect(), hidden: false, free: false, latest: false,
                    inputs: inputs(v), tools: v["capabilities"]["tools"].as_bool().unwrap_or(false), speed: speed::parse(&v["speed"]) }
            }).collect();
            speed::settle(&mut cat.models);
        }
        self.load_limits(&fixture["models"]);
        // A fixture may name its providers too, as the server's `/api/provider` does.
        self.load_providers(&fixture["providers"]);
        let cat = &mut *self.catalog;
        cat.agents = fixture["agents"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        cat.agent_labels.clear();
        cat.agent_notes.clear();
        cat.agent_source = AgentSource::World;
    }

    /// The server's `/api/provider`: the name a model's group header says, where `/api/model`
    /// only names the provider by id. A provider the list leaves out, or names as its id, keeps
    /// its id; the groups stay keyed by the id. A list that names nothing leaves
    /// the headers as they are, and a fixture may give one too.
    pub fn load_providers(&mut self, providers: &Value) {
        let (names, order, integrations) = parse_providers_parts(providers);
        let cat = &mut *self.catalog;
        cat.provider_order = order;
        cat.providers = names;
        cat.provider_integrations = integrations;
        cat.cache.active_providers = 0;
        if cat.providers.is_empty() {
            return;
        }
        // The provider list may land after the models do.
        for m in &mut cat.models {
            m.group = cat.providers.get(&m.provider).cloned().unwrap_or_else(|| m.provider.clone());
        }
        cat.cache.active_models_providers = 0;
    }

    /// The OpenCode integration's provider ids, by id over every provider so a search that hides
    /// `"opencode"` still keeps them together (`packages/app/src/providers/models/picker-sections.ts`).
    pub(crate) fn console_provider_ids(&self) -> HashSet<String> {
        workspace::console_provider_group(self).map(|g| g.provider_ids).unwrap_or_default()
    }

    /// The server's `/api/model` and `/api/agent` lists: variants are `{ id }` objects there.
    /// Deprecated models are left out, as Desktop leaves them out of its catalog.
    pub fn load_live(&mut self, models: &Value, agents: &Value) {
        self.load_models(models);
        self.load_agents(agents);
    }

    pub fn load_models(&mut self, models: &Value) {
        let now = wall_ms();
        {
            let cat = &mut *self.catalog;
            cat.models = worlds::models(models, &cat.providers, now);
            cat.cache.active_models = 0;
            cat.cache.active_models_providers = cat.cache.active_providers;
        }
        self.load_limits(models);
    }

    pub fn load_agents(&mut self, agents: &Value) {
        let rows = worlds::agents(agents);
        let cat = &mut *self.catalog;
        cat.agents = rows.ids;
        cat.agent_labels = rows.labels;
        cat.agent_notes = rows.notes;
        cat.agent_models = rows.models;
        cat.agent_source = rows.source;
        cat.cache.active_agents = 0;
    }

    /// The server's `/api/config` documents: the last that names a `model` decides, as
    /// "provider/model" or `{ providerID, model, variant }` (`configured.ts`).
    pub fn load_config(&mut self, config: &Value) {
        let configured = parse_config_value(config);
        let cat = &mut *self.catalog;
        cat.configured = configured;
        cat.cache.active_config = 0;
    }

    /// Whether any connected provider beyond keyless free OpenCode Zen models is available
    /// (`providers/catalog/providers.ts:96-109`).
    pub fn has_paid_provider(&self) -> bool {
        let cat = &*self.catalog;
        let connected = |id: &str| cat.provider_order.is_empty() || cat.provider_order.iter().any(|p| p == id);
        cat.provider_order.iter().any(|id| id != "opencode")
            || cat.models.iter().any(|m| connected(&m.provider) && (m.provider != "opencode" || !m.free))
    }

    /// Desktop's model when neither the session nor its agent names one (`selection.tsx:366-404`):
    /// the configured model, else the most recent pick, else the first model of the first
    /// connected provider, each only while a connected provider lists it.
    pub fn fallback_model(&self) -> Option<ModelRef> {
        let cat = &*self.catalog;
        let connected = |provider: &str| cat.provider_order.is_empty() || cat.provider_order.iter().any(|p| p == provider);
        let find = |provider: &str, id: &str| cat.models.iter().find(|m| m.provider == provider && m.id == id && connected(provider));
        let pick = |m: &Model| ModelRef { id: m.id.clone(), provider: m.provider.clone(), variant: String::new() };
        let configured = cat.configured.clone().filter(|c| find(&c.provider, &c.id).is_some());
        configured
            .or_else(|| self.prefs.recent.iter().find_map(|k| k.split_once(':').and_then(|(p, id)| find(p, id))).map(pick))
            .or_else(|| match cat.provider_order.is_empty() {
                true => cat.models.first().map(pick),
                false => cat.provider_order.iter().find_map(|p| cat.models.iter().find(|m| m.provider == *p)).map(pick),
            })
    }

    /// Reads `limit.context` from a list of models, keyed by `provider` or `providerID`.
    pub fn load_limits(&mut self, models: &Value) {
        let cat = &mut *self.catalog;
        accumulate_limits(models, &mut cat.limits, &mut cat.input_costs, &mut cat.paid);
    }

    /// Lights the row `key` (Desktop's `list.setActive`).
    pub fn activate(&mut self, key: String) {
        self.active.set(key);
    }

    /// The pointer moved onto row `key` (`list-machine.ts` `pointer.move`).
    pub fn point(&mut self, key: String) {
        self.active.step(crate::popover::HighlightEvent::Pointer(key));
    }

    /// The search's text changed: a new query lights its first row (`list-machine.ts`
    /// `query.change`, whose answer opens on `keys[0]`).
    pub fn query_changed(&mut self) {
        self.active.step(crate::popover::HighlightEvent::QueryChanged);
    }

    /// Picking the model `key` now runs it with `effort` ("" for its default).
    pub fn stage_effort(&mut self, key: &str, effort: &str) {
        self.staged.insert(key.to_owned(), effort.to_owned());
    }

    /// Whether the model is listed: as Manage models set it, else as Desktop lists it by default
    /// (`models.tsx:128-140`).
    pub fn visible(&self, m: &Model) -> bool {
        self.prefs.visibility(&m.key).unwrap_or(!m.hidden)
    }

    /// Whether the model reads images and PDFs itself (`capabilities.input`), as Desktop's composer
    /// asks the selected model (`destination.ts:25`, `session/composer/controller.ts:79`); neither
    /// for a model the server doesn't list.
    pub fn attachment_input(&self, m: &ModelRef) -> AttachmentInput {
        let models = &self.catalog.models;
        let has = |kind: &str| models.iter().any(|x| x.id == m.id && x.provider == m.provider && x.inputs.iter().any(|i| i == kind));
        AttachmentInput { image: has("image"), pdf: has("pdf") }
    }

    pub fn model_name(&self, m: &ModelRef) -> String {
        self.catalog.models.iter().find(|x| x.id == m.id && x.provider == m.provider).map_or_else(|| m.display(), |x| x.name.clone())
    }

    /// The provider before the model's name in the composer (`composerProviderName`): its
    /// name, or its id when the server doesn't name it; none for OpenCode's own models.
    pub fn provider_label(&self, m: &ModelRef) -> Option<String> {
        if m.provider.is_empty() || m.provider == "opencode" {
            return None;
        }
        Some(self.catalog.providers.get(&m.provider).cloned().unwrap_or_else(|| m.provider.clone()))
    }
}

fn parse_providers_parts(
    providers: &Value,
) -> (HashMap<String, String>, Vec<String>, HashMap<String, String>) {
    let items = providers.as_array().map_or(&[][..], Vec::as_slice);
    let order = items.iter().filter_map(|p| p["id"].as_str()).map(str::to_owned).collect();
    let names = items.iter().filter_map(|p| {
        let (id, name) = (p["id"].as_str()?, p["name"].as_str()?);
        (!name.is_empty() && name != id).then(|| (id.to_owned(), name.to_owned()))
    }).collect();
    let integrations = items.iter().filter_map(|p| {
        let (id, integration) = (p["id"].as_str()?, p["integrationID"].as_str()?);
        (!integration.is_empty()).then(|| (id.to_owned(), integration.to_owned()))
    }).collect();
    (names, order, integrations)
}

fn parse_config_value(config: &Value) -> Option<ModelRef> {
    let list = config.as_array().or_else(|| config["data"].as_array());
    let last = list.into_iter().flatten().rfind(|e| e["type"] == "document" && !e["info"]["model"].is_null());
    last.map(|e| &e["info"]["model"]).and_then(|m| match m.as_str() {
        Some(s) => s.split_once('/').map(|(provider, id)| ModelRef { id: id.to_owned(), provider: provider.to_owned(), variant: String::new() }),
        None => Some(ModelRef {
            id: m["model"].as_str().unwrap_or("").to_owned(),
            provider: m["providerID"].as_str().unwrap_or("").to_owned(),
            variant: m["variant"].as_str().unwrap_or("").to_owned(),
        }),
    })
}

fn accumulate_limits(
    models: &Value,
    limits: &mut HashMap<String, u64>,
    input_costs: &mut HashMap<String, f64>,
    paid: &mut HashSet<String>,
) {
    for m in models.as_array().into_iter().flatten() {
        let Some(id) = m["id"].as_str() else { continue };
        let provider = m["providerID"].as_str().or(m["provider"].as_str()).unwrap_or("");
        if let Some(n) = m["limit"]["context"].as_u64() {
            limits.insert(format!("{provider}:{id}"), n);
        }
        // Desktop's `showCost`: any tier's input, output or cache costs something.
        let cost = &m["cost"];
        let costs = cost.as_array().map_or(std::slice::from_ref(cost), Vec::as_slice);
        if let Some(input) = costs.iter().find(|c| c.get("tier").is_none()).or(costs.first()).and_then(|c| c["input"].as_f64()) {
            input_costs.insert(format!("{provider}:{id}"), input);
        }
        let is_paid = costs.iter().any(|c| [&c["input"], &c["output"], &c["cache"]["read"], &c["cache"]["write"]].iter().any(|v| v.as_f64().is_some_and(|x| x > 0.0)));
        if is_paid {
            paid.insert(format!("{provider}:{id}"));
        }
    }
}

/// The server's `capabilities.input` (a list, or Desktop's `{ text: true, … }`) in Desktop's
/// order (`details.tsx:13`).
fn inputs(m: &Value) -> Vec<String> {
    let input = &m["capabilities"]["input"];
    let has = |kind: &str| input.as_array().map_or_else(|| input[kind].as_bool().unwrap_or(false), |list| list.iter().any(|v| v == kind));
    ["text", "image", "pdf", "audio", "video"].into_iter().filter(|k| has(k)).map(str::to_owned).collect()
}

