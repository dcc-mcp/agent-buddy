//! Deterministic RFC-0002 §3.2 state-machine reducer for `agent-buddy-daemon`.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use agent_buddy_protocol::ToolKind;

use agent_buddy_protocol::{
    BuddyEvent, BuddyRole, BuddyStatus, DEFAULT_DONE_DECAY_MS, DEFAULT_EXPRESSION_TTL_MS,
    DEFAULT_FAILED_DECAY_MS, DEFAULT_INTERACTION_TTL_MS, DEFAULT_SPAWN_STAGGER_MS,
    DEFAULT_YIELD_TTL_MS, DaemonSnapshot, ExpressionState, InteractionPhase, InteractionState,
    MAX_EXPRESSION_TEXT_CHARS, MAX_EXPRESSION_TTL_MS, PROTOCOL_VERSION, RECENT_EVENTS_CAPACITY,
    SessionSnapshot, TargetRef, TimestampedBuddyEvent, YieldOverlayRequest,
};

use crate::renderer::{CHILD_REVEAL_DELAY_MS, SESSION_ARRIVAL_NOTICE_MS};

/// Default fail-safe timeout (ms) for active statuses (`Busy`/`Capture`/`Search`/`Connecting`)
/// that never receive a terminal `Done`/`Failed`/`SessionEnd` event.
pub const DEFAULT_ACTIVE_STATUS_TTL_MS: u64 = 12_000;

/// Configurable timing invariants for [`BuddyReducer`] (defaults match RFC-0002).
#[derive(Debug, Clone, Copy)]
pub struct ReducerConfig {
    pub spawn_stagger_ms: u64,
    pub done_decay_ms: u64,
    pub failed_decay_ms: u64,
    pub interaction_ttl_ms: u64,
    pub active_status_ttl_ms: u64,
    pub recent_events_capacity: usize,
}

impl Default for ReducerConfig {
    fn default() -> Self {
        Self {
            spawn_stagger_ms: DEFAULT_SPAWN_STAGGER_MS,
            done_decay_ms: DEFAULT_DONE_DECAY_MS,
            failed_decay_ms: DEFAULT_FAILED_DECAY_MS,
            interaction_ttl_ms: DEFAULT_INTERACTION_TTL_MS,
            active_status_ttl_ms: DEFAULT_ACTIVE_STATUS_TTL_MS,
            recent_events_capacity: RECENT_EVENTS_CAPACITY,
        }
    }
}

/// Local presentation metadata follows the elected work claim. It never enters
/// query snapshots, event history, HTTP streams or the work-status election.
#[derive(Debug, Default, Clone)]
pub struct PresentationContext {
    pub owners: HashSet<String>,
    pub tools: HashMap<String, ToolKind>,
    pub(crate) superseded_phases: HashSet<String>,
    pub(crate) parallel_windows: Vec<SessionSnapshot>,
}

impl PresentationContext {
    /// A review permits exactly one binding per logical session. Extra views
    /// always represent another window, even if their synthetic IDs look valid.
    pub fn matches_window_scope(
        &self,
        snapshot: &DaemonSnapshot,
        allowed: &BTreeMap<String, (u32, u64)>,
    ) -> bool {
        self.parallel_windows.is_empty()
            && snapshot.sessions.iter().all(|session| {
                allowed.get(&session.session).is_some_and(|&(pid, hwnd)| {
                    session
                        .target
                        .as_ref()
                        .is_some_and(|target| target.pid == Some(pid) && target.hwnd == Some(hwnd))
                })
            })
    }

    fn project_work(&mut self, id: &str, rec: &SessionRecord) {
        if let Some(tool) = rec.active_tool {
            self.tools.insert(id.to_owned(), tool.kind);
        }
        if rec.phase_superseded && rec.snapshot.orav_phase.is_some() {
            self.superseded_phases.insert(id.to_owned());
        }
    }

    /// One logical session can have several independent connection owners.
    /// Only simultaneous work at distinct, fully bound windows needs a second
    /// companion. Detached cues and PID-only hints cannot create a new one.
    fn project_windows(
        &mut self,
        actor: &Actor,
        primary: &SessionRecord,
        claimed: impl Fn(&str) -> bool,
    ) {
        if actor.work.len() < 2 {
            return;
        }
        let exact = |s: &SessionSnapshot| {
            let target = s.target.as_ref()?;
            Some((
                target.pid.filter(|p| *p != 0)?,
                target.hwnd.filter(|h| *h != 0)?,
            ))
        };
        let Some(main) = exact(&primary.snapshot) else {
            return;
        };
        let mut windows = BTreeMap::<_, &SessionRecord>::new();
        for (owner, rec) in &actor.work {
            if owner.is_none() || !rec.presentation_rank().0 {
                continue;
            }
            let Some(key) = exact(&rec.snapshot) else {
                continue;
            };
            if key.1 == main.1 {
                continue;
            }
            windows
                .entry(key)
                .and_modify(|old| {
                    if rec.presentation_rank() >= old.presentation_rank() {
                        *old = rec;
                    }
                })
                .or_insert(rec);
        }
        for ((pid, hwnd), rec) in windows {
            // This identity exists only in the local render plan. It cannot
            // receive IPC messages, authorize input or keep an owner alive.
            let mut view = rec.snapshot.clone();
            view.session = format!("{}@{pid}:{hwnd:x}", actor.session);
            while claimed(&view.session) || self.owners.contains(&view.session) {
                view.session.push('#');
            }
            view.expression = None; // The logical session already displays the shared cue.
            self.project_work(&view.session, rec);
            self.owners.insert(view.session.clone());
            self.parallel_windows.push(view);
        }
    }

    /// v2 reports the last observed ORAV phase even across status updates.
    /// A subsequent execution must not inherit a previous wait or success.
    pub(crate) fn for_overlay<'a>(
        &self,
        source: &'a DaemonSnapshot,
    ) -> std::borrow::Cow<'a, DaemonSnapshot> {
        use std::borrow::Cow;
        if self.superseded_phases.is_empty() && self.parallel_windows.is_empty() {
            return Cow::Borrowed(source);
        }
        let mut display = source.clone();
        display.sessions.extend_from_slice(&self.parallel_windows);
        for session in &mut display.sessions {
            if self.superseded_phases.contains(&session.session) {
                session.orav_phase = None;
                session.orav_ok = None;
            }
        }
        Cow::Owned(display)
    }
}

#[derive(Debug, Clone, Copy)]
struct ActiveTool {
    kind: ToolKind,
    expires_at_ms: u64,
}

#[derive(Debug, Clone)]
struct SessionRecord {
    snapshot: SessionSnapshot,
    active_tool: Option<ActiveTool>,
    phase_superseded: bool,
    decay_at_ms: Option<u64>,
    tracked_pid: Option<(u32, bool)>,
    last_pid_check_ms: u64,
    focus: Option<(u64, TargetRef)>,
    /// True when this record was created solely to display a one-shot cue, so it can be
    /// reaped once the cue expires unless ordinary session telemetry took ownership.
    cue_only: bool,
    /// Freshness of the last real work-status update, independent of presentation cues.
    /// The fail-safe active-status clock must use this and not `snapshot.updated_at_ms`.
    status_updated_at_ms: u64,
}

impl SessionRecord {
    fn presentation_rank(&self) -> (bool, bool, bool, u8, u64) {
        let s = &self.snapshot;
        let active = matches!(
            s.status,
            BuddyStatus::Busy
                | BuddyStatus::Capture
                | BuddyStatus::Search
                | BuddyStatus::Waiting
                | BuddyStatus::Connecting
        );
        (
            active || s.active_interaction.is_some(),
            active,
            s.active_interaction.is_some(),
            s.status.priority(),
            s.updated_at_ms,
        )
    }
}

// None represents the shared detached lifetime used by one-shot, stdio and HTTP clients.
type Owner = Option<u64>;

#[derive(Debug)]
struct Actor {
    session: String,
    explicit_start: bool,
    work: BTreeMap<Owner, SessionRecord>,
}

impl Actor {
    fn new(session: &str, owner: Owner, now: u64) -> Self {
        let record = SessionRecord {
            active_tool: None,
            phase_superseded: false,
            snapshot: SessionSnapshot {
                session: session.to_owned(),
                role: BuddyRole::Lead,
                parent: None,
                label: session.to_owned(),
                dcc_type: None,
                status: BuddyStatus::Idle,
                detail: None,
                progress: None,
                orav_phase: None,
                orav_ok: None,
                active_interaction: None,
                expression: None,
                target: None,
                spawned_at_ms: now,
                updated_at_ms: now,
            },
            decay_at_ms: None,
            tracked_pid: None,
            last_pid_check_ms: now,
            focus: None,
            cue_only: false,
            status_updated_at_ms: now,
        };
        Self {
            session: session.to_owned(),
            explicit_start: false,
            work: BTreeMap::from([(owner, record)]),
        }
    }

    fn visible(&self) -> &SessionSnapshot {
        &self.visible_record().snapshot
    }

    fn visible_record(&self) -> &SessionRecord {
        self.work
            .values()
            .max_by_key(|rec| rec.presentation_rank())
            .expect("a retained actor has at least one owner")
    }

    // Only the originating owner's observations are stored. At read time, a
    // unique live binding may supply missing display information.
    fn resolved_target(&self, observed: Option<&TargetRef>) -> Option<TargetRef> {
        if observed.is_some_and(|t| t.hwnd.is_some() || t.pid.is_none_or(|pid| pid == 0)) {
            return observed.cloned();
        }
        let mut targets = self
            .work
            .values()
            .filter_map(|rec| rec.snapshot.target.as_ref());
        if let Some(target) = observed {
            let mut windows = targets
                .filter(|t| t.pid == target.pid)
                .filter_map(|t| t.hwnd.filter(|h| *h != 0));
            let mut display = target.clone();
            if let Some(hwnd) = windows.next()
                && windows.all(|other| other == hwnd)
            {
                display.hwnd = Some(hwnd);
            }
            return Some(display);
        }
        let first = targets.next()?;
        let mut display = first.clone();
        for other in targets {
            if other.pid != display.pid {
                return None;
            }
            match (display.hwnd, other.hwnd) {
                (Some(a), Some(b)) if a != b => return None,
                (None, Some(_)) => display = other.clone(),
                _ => {}
            }
        }
        Some(display)
    }

    fn snapshot(&self) -> SessionSnapshot {
        let mut visible = self.visible().clone();
        visible.target = self.resolved_target(visible.target.as_ref());
        if let Some(interaction) = &mut visible.active_interaction {
            if let Some(target) = self.resolved_target(Some(&interaction.target)) {
                interaction.target = target;
            }
        } else if let Some(binding) = &visible.target
            && binding.hwnd.is_some_and(|h| h != 0)
        {
            visible.active_interaction = self
                .work
                .values()
                .filter_map(|r| r.snapshot.active_interaction.as_ref())
                .filter_map(|interaction| {
                    let target = self.resolved_target(Some(&interaction.target))?;
                    (target.pid == binding.pid && target.hwnd == binding.hwnd)
                        .then_some((interaction, target))
                })
                .max_by_key(|(i, _)| i.updated_at_ms)
                .map(|(i, target)| InteractionState {
                    target,
                    ..i.clone()
                });
        }
        // Expression is presentation-only: pick the freshest still-live cue across all
        // claims, even when the work-status winner is a different claim (e.g. a managed
        // Busy session and a detached CLI Express). Each record's cue reaps with its owner.
        let live_expression = self
            .work
            .values()
            .filter_map(|rec| rec.snapshot.expression.as_ref())
            .max_by_key(|expr| expr.started_at_ms)
            .cloned();
        visible.expression = live_expression;
        visible
    }

    fn ensure_work(&mut self, owner: Owner, now: u64) {
        if self.work.contains_key(&owner) {
            return;
        }
        let mut snapshot = self.visible().clone();
        reset_session_to_idle(&mut snapshot, now);
        snapshot.target = None;
        self.work.insert(
            owner,
            SessionRecord {
                snapshot,
                active_tool: None,
                phase_superseded: false,
                decay_at_ms: None,
                tracked_pid: None,
                last_pid_check_ms: now,
                focus: None,
                cue_only: false,
                status_updated_at_ms: now,
            },
        );
    }

    fn start(
        &mut self,
        owner: Owner,
        role: BuddyRole,
        parent: Option<String>,
        label: String,
        dcc_type: Option<String>,
        now: u64,
    ) {
        self.ensure_work(owner, now);
        self.work
            .get_mut(&owner)
            .expect("claimed session")
            .active_tool = None;
        if owner.is_none() {
            let rec = self.work.get_mut(&owner).expect("detached work exists");
            reset_session_to_idle(&mut rec.snapshot, now);
            rec.snapshot.role = role;
            rec.snapshot.label = label;
            rec.snapshot.parent = parent;
            rec.snapshot.dcc_type = dcc_type;
            rec.decay_at_ms = None;
            rec.focus = None;
            self.explicit_start = true;
            return;
        }
        for (_, work) in self.work.iter_mut().filter(|(id, _)| id.is_some()) {
            let s = &mut work.snapshot;
            if !self.explicit_start {
                s.role = role;
            }
            if s.parent.is_none() {
                s.parent.clone_from(&parent);
            }
            if s.dcc_type.is_none() {
                s.dcc_type.clone_from(&dcc_type);
            }
            if (!self.explicit_start || s.label.is_empty() || s.label == self.session)
                && !label.is_empty()
            {
                s.label.clone_from(&label);
            }
        }
        self.explicit_start = true;
    }

    fn bind(&mut self, owner: Owner, mut target: TargetRef, now: u64) -> TargetRef {
        let rec = self.work.get_mut(&owner).expect("binding owner exists");
        if let Some(old) = &rec.snapshot.target {
            if target.hwnd.is_none() && target.pid.is_some_and(|p| p != 0 && Some(p) == old.pid) {
                target.hwnd = old.hwnd.filter(|h| *h != 0);
            }
            if old.pid != target.pid || (old.hwnd.is_some() && old.hwnd != target.hwnd) {
                rec.snapshot.active_interaction = None;
                rec.active_tool = None;
                rec.phase_superseded = true;
                rec.focus = None;
            }
        }
        rec.snapshot.target = Some(target.clone());
        sync_tracked_pid(rec, now);
        target
    }

    fn release(&mut self, owner: Owner) -> bool {
        self.work.remove(&owner).is_some()
    }
}

const PID_LIVENESS_SWEEP_MS: u64 = 500;

#[cfg(windows)]
pub(crate) fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;
    unsafe extern "system" {
        fn OpenProcess(
            dwDesiredAccess: u32,
            bInheritHandle: i32,
            dwProcessId: u32,
        ) -> *mut core::ffi::c_void;
        fn GetExitCodeProcess(hProcess: *mut core::ffi::c_void, lpExitCode: *mut u32) -> i32;
        fn CloseHandle(hObject: *mut core::ffi::c_void) -> i32;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return std::io::Error::last_os_error().raw_os_error() == Some(5);
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        let _ = CloseHandle(handle);
        ok != 0 && exit_code == STILL_ACTIVE
    }
}

#[cfg(unix)]
pub(crate) fn is_process_alive(pid: u32) -> bool {
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    let rc = unsafe { kill(pid as i32, 0) };
    if rc == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(1)
}

#[cfg(not(any(windows, unix)))]
pub(crate) fn is_process_alive(_pid: u32) -> bool {
    false
}

fn sync_tracked_pid(rec: &mut SessionRecord, now_ms: u64) {
    if rec.snapshot.target.as_ref().and_then(|t| t.pid).is_none() {
        rec.tracked_pid = None;
    }
    if let Some(pid) = rec
        .snapshot
        .target
        .as_ref()
        .and_then(|t| t.pid)
        .filter(|&pid| rec.tracked_pid.map(|(p, _)| p) != Some(pid))
    {
        rec.tracked_pid = Some((pid, is_process_alive(pid)));
        rec.last_pid_check_ms = now_ms;
    }
}

#[derive(Debug, Clone, Copy)]
struct YieldLease {
    #[allow(dead_code)]
    hwnd: Option<u64>,
    deadline_ms: u64,
}

/// Deterministic, clock-injectable state reducer enforcing RFC-0002 §3.2 invariants.
#[derive(Debug)]
pub struct BuddyReducer {
    config: ReducerConfig,
    seq: u64,
    sessions: BTreeMap<String, Actor>,
    pending_spawns: VecDeque<Actor>,
    last_spawn_at_ms: Option<u64>,
    // Correlation tokens are unique only within a client connection.
    active_yields: HashMap<(Owner, u64), YieldLease>,
    // Daemon-owned persistent user hide state (not tied to any IPC connection).
    user_hidden: Option<(u64, u64)>,
    recent_events: VecDeque<TimestampedBuddyEvent>,
    /// Earliest pending planner replan deadline: either a session-start arrival
    /// notice expiring or a dispatched child passing its reveal delay. Both are
    /// observable to the renderer even when no session field changes.
    replan_deadline_ms: Option<u64>,
    /// Sticky until the deadline crossing has been republished to the renderer.
    /// A read-only `snapshot()` may observe the crossing first via `tick()`; this
    /// flag guarantees the republish path still emits exactly one fresh snapshot.
    replan_republish_pending: bool,
    query_expired_yield: bool,
}

impl Default for BuddyReducer {
    fn default() -> Self {
        Self::new(ReducerConfig::default())
    }
}

impl BuddyReducer {
    pub fn new(config: ReducerConfig) -> Self {
        Self {
            config,
            seq: 0,
            sessions: BTreeMap::new(),
            pending_spawns: VecDeque::new(),
            last_spawn_at_ms: None,
            active_yields: HashMap::new(),
            user_hidden: None,
            recent_events: VecDeque::with_capacity(config.recent_events_capacity),
            replan_deadline_ms: None,
            replan_republish_pending: false,
            query_expired_yield: false,
        }
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn is_yielded(&self) -> bool {
        self.user_hidden.is_some() || !self.active_yields.is_empty()
    }

    pub fn is_user_hidden(&self) -> bool {
        self.user_hidden.is_some()
    }

    pub(crate) fn user_hidden_state(&self) -> Option<(u64, u64)> {
        self.user_hidden
    }

    pub(crate) fn restore_user_hidden_state(&mut self, state: Option<(u64, u64)>) {
        if self.user_hidden != state {
            self.user_hidden = state;
            self.seq = self.seq.saturating_add(1);
        }
    }

    /// True when any visible or queued (stagger-pending) session has active work
    /// or an open interaction.
    pub fn has_active_work(&self) -> bool {
        let is_active = |status: BuddyStatus, interaction: bool| {
            matches!(
                status,
                BuddyStatus::Capture
                    | BuddyStatus::Search
                    | BuddyStatus::Busy
                    | BuddyStatus::Waiting
                    | BuddyStatus::Connecting
            ) || interaction
        };
        self.sessions
            .values()
            .chain(self.pending_spawns.iter())
            .any(|actor| {
                let vis = actor.visible();
                is_active(vis.status, vis.active_interaction.is_some())
                    || actor.work.values().any(|rec| {
                        is_active(
                            rec.snapshot.status,
                            rec.snapshot.active_interaction.is_some(),
                        )
                    })
            })
    }

    /// Connection ownership is presentation context; the public scalar snapshot
    /// continues to report the actual per-command status.
    pub(crate) fn owned_sessions(&self) -> std::collections::HashSet<String> {
        self.sessions
            .values()
            .filter(|a| a.work.keys().any(Option::is_some))
            .map(|a| a.session.clone())
            .collect()
    }

    pub(crate) fn presentation_context(&self) -> PresentationContext {
        let mut context = PresentationContext {
            owners: self.owned_sessions(),
            ..Default::default()
        };
        for actor in self.sessions.values() {
            let rec = actor.visible_record();
            context.project_work(&actor.session, rec);
            context.project_windows(actor, rec, |id| self.sessions.contains_key(id));
        }
        context
    }

    pub fn role_for_session(&self, session: &str) -> BuddyRole {
        if let Some(rec) = self.sessions.get(session) {
            return rec.visible().role;
        }
        if let Some(rec) = self.pending_spawns.iter().find(|r| r.session == session) {
            return rec.visible().role;
        }
        BuddyRole::Lead
    }

    /// Recompute the earliest still-live planner replan deadline. Two deadlines
    /// must force a fresh snapshot even when no session field changes:
    ///   1. A session-start arrival notice expiring (`Connected` must be dropped).
    ///   2. A freshly dispatched child passing its reveal delay. With a desktop
    ///      director active the planner hides the child for `CHILD_REVEAL_DELAY_MS`;
    ///      without a snapshot at that boundary the child never shows `Connected`
    ///      before the notice expires at `SESSION_ARRIVAL_NOTICE_MS`.
    ///
    /// Called whenever the relevant state changes; `tick` consumes the deadline
    /// to force exactly one replan at the earliest boundary.
    fn refresh_replan_deadline(&mut self, now_ms: u64) {
        let arrival_expiry = self
            .recent_events
            .iter()
            .filter(|entry| matches!(entry.event, BuddyEvent::SessionStart { .. }))
            .map(|entry| entry.timestamp_ms.saturating_add(SESSION_ARRIVAL_NOTICE_MS));
        // A child is revealed after the reveal delay from its spawn. Only a child
        // under a parent can be delayed (the planner checks `parent.is_some()`);
        // matching that keeps the deadline free of no-op wakes for root sessions.
        let child_reveal = self.sessions.values().filter_map(|rec| {
            if rec.visible().parent.is_some() {
                Some(
                    rec.visible()
                        .spawned_at_ms
                        .saturating_add(CHILD_REVEAL_DELAY_MS),
                )
            } else {
                None
            }
        });
        // One-shot expressions expire independently of work status; force a replan so the
        // cue disappears on time even when no session field changes.
        let expression_expiry = self.sessions.values().filter_map(|rec| {
            rec.visible()
                .expression
                .as_ref()
                .filter(|expr| !expr.gesture.is_sustained())
                .map(|expr| expr.expires_at_ms)
        });
        self.replan_deadline_ms = arrival_expiry
            .chain(child_reveal)
            .chain(expression_expiry)
            .filter(|&deadline| deadline > now_ms)
            .min();
    }

    /// Whether a planner replan deadline crossed. Returns `true` at most once
    /// per deadline; the sticky pending flag survives read-only `snapshot()` ticks
    /// until the caller republishes with `take`.
    pub fn replan_due(&self) -> bool {
        self.replan_republish_pending
    }

    /// Clear the sticky replan flag after the caller has emitted a fresh snapshot.
    pub fn take_replan_due(&mut self) -> bool {
        let pending = self.replan_republish_pending;
        self.replan_republish_pending = false;
        pending
    }

    pub(crate) fn tick_for_query(&mut self, now_ms: u64) {
        let yielded = self.is_yielded();
        if self.tick(now_ms) {
            self.replan_republish_pending = true;
            self.query_expired_yield |= yielded && !self.is_yielded();
        }
    }

    pub(crate) fn take_expired_yield(&mut self) -> bool {
        std::mem::take(&mut self.query_expired_yield)
    }

    /// Advance internal timers (spawn stagger release, status decay, stuck interaction
    /// expiration, arrival-notice expiry, and yield lease TTL sweep). Returns
    /// `true` if any observable state changed.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        self.tick_with_liveness(now_ms, is_process_alive)
    }

    fn tick_with_liveness(&mut self, now_ms: u64, is_alive: impl Fn(u32) -> bool) -> bool {
        let mut changed = false;

        // 0. Arrival-notice expiry and child-reveal are observable to the renderer
        // even when no session field changes: force a replan at the earliest such
        // deadline so a delayed child shows "Connected" on reveal and the transient
        // presentation is dropped on notice expiry.
        if self
            .replan_deadline_ms
            .is_some_and(|deadline| now_ms >= deadline)
        {
            self.replan_republish_pending = true;
            self.refresh_replan_deadline(now_ms);
            changed = true;
        }

        // 1. Release queued SessionStart spawns respecting >= spawn_stagger_ms interval.
        while let Some(front) = self.pending_spawns.front() {
            let release_at = match self.last_spawn_at_ms {
                None => now_ms,
                Some(last) => last.saturating_add(self.config.spawn_stagger_ms),
            };
            if now_ms < release_at {
                break;
            }
            let _ = front;
            if let Some(mut rec) = self.pending_spawns.pop_front() {
                for work in rec.work.values_mut() {
                    work.snapshot.spawned_at_ms = release_at;
                    work.snapshot.updated_at_ms = work.snapshot.updated_at_ms.max(release_at);
                    // A status accepted while the actor was queued gets its full fail-safe
                    // window from the moment it becomes visible. Cues never touch this clock.
                    work.status_updated_at_ms = work.status_updated_at_ms.max(release_at);
                }
                self.sessions.insert(rec.session.clone(), rec);
                self.last_spawn_at_ms = Some(release_at);
                changed = true;
            }
        }
        if changed {
            // A released child starts its reveal-delay window at `spawned_at_ms`.
            self.refresh_replan_deadline(now_ms);
        }

        // 2. Reap sessions whose verified-alive OS host process terminated abruptly (SIGKILL / TerminateProcess).
        self.sessions.retain(|_, actor| {
            actor.work.retain(|owner, rec| {
                if let Some((pid, true)) = rec.tracked_pid
                    && now_ms >= rec.last_pid_check_ms.saturating_add(PID_LIVENESS_SWEEP_MS)
                {
                    rec.last_pid_check_ms = now_ms;
                    if !is_alive(pid) {
                        changed = true;
                        if owner.is_none() {
                            return false;
                        }
                        // The target disappeared; the connection still owns its claim.
                        rec.snapshot.target = None;
                        rec.tracked_pid = None;
                        rec.focus = None;
                        rec.decay_at_ms = None;
                        reset_session_to_idle(&mut rec.snapshot, now_ms);
                    }
                }
                if let Some(decay_at) = rec.decay_at_ms
                    && now_ms >= decay_at
                {
                    // A previous action's Done badge can expire in the middle of
                    // the next drag. Decay only the badge. The gesture has its own
                    // end/cancel, owner-disconnect and fail-safe boundaries.
                    let active = rec.snapshot.active_interaction.take();
                    reset_session_to_idle(&mut rec.snapshot, decay_at);
                    rec.snapshot.active_interaction = active;
                    rec.decay_at_ms = None;
                    changed = true;
                } else if rec.snapshot.status != BuddyStatus::Idle
                    && rec.decay_at_ms.is_none()
                    && owner.is_none()
                    && self.config.active_status_ttl_ms > 0
                    && now_ms
                        >= rec
                            .status_updated_at_ms
                            .saturating_add(self.config.active_status_ttl_ms)
                {
                    reset_session_to_idle(&mut rec.snapshot, now_ms);
                    changed = true;
                }
                // Even owned connections may remain alive indefinitely. Only another
                // marked status renews the presentation lease, never a cue or a ping.
                if let Some(tool) = rec.active_tool
                    && (!matches!(
                        rec.snapshot.status,
                        BuddyStatus::Busy | BuddyStatus::Search | BuddyStatus::Waiting
                    ) || now_ms >= tool.expires_at_ms)
                {
                    rec.active_tool = None;
                    changed = true;
                }
                if let Some(ref inter) = rec.snapshot.active_interaction
                    && now_ms
                        >= inter.updated_at_ms.saturating_add(
                            if owner.is_some()
                                && matches!(
                                    &inter.kind,
                                    agent_buddy_protocol::InteractionKind::Drag { .. }
                                )
                            {
                                // The native drag contract allows ten seconds. Bound
                                // orphaned gestures even on a still-live connection.
                                self.config
                                    .interaction_ttl_ms
                                    .max(DEFAULT_ACTIVE_STATUS_TTL_MS)
                            } else {
                                self.config.interaction_ttl_ms
                            },
                        )
                {
                    rec.snapshot.active_interaction = None;
                    if rec
                        .active_tool
                        .is_some_and(|tool| tool.kind == ToolKind::Cua)
                    {
                        rec.active_tool = None;
                    }
                    rec.snapshot.updated_at_ms = now_ms;
                    changed = true;
                }
                // Expire one-shot presentation cues. Sustained cues (sleep) live until a
                // later Express or SessionEnd; transient cues fall back to their TTL.
                let cue_expired = rec.snapshot.expression.as_ref().is_some_and(|expr| {
                    !expr.gesture.is_sustained() && now_ms >= expr.expires_at_ms
                });
                if cue_expired {
                    rec.snapshot.expression = None;
                    changed = true;
                }
                // A record created only to display a cue is reaped when the cue is gone,
                // unless ordinary session telemetry has since taken ownership.
                !(cue_expired && rec.cue_only)
            });
            !actor.work.is_empty()
        });

        // 3. Sweep expired YieldOverlay leases and persistent user hide TTL.
        let before_yields = self.active_yields.len();
        self.active_yields
            .retain(|_, lease| now_ms < lease.deadline_ms);
        if self.active_yields.len() != before_yields {
            changed = true;
        }
        if let Some((_, deadline_ms)) = self.user_hidden
            && now_ms >= deadline_ms
        {
            self.user_hidden = None;
            changed = true;
        }

        if changed {
            self.seq = self.seq.saturating_add(1);
        }
        changed
    }

    /// Apply a fire-and-forget [`BuddyEvent`] at timestamp `now_ms`.
    pub fn apply_event(&mut self, event: BuddyEvent, now_ms: u64) -> TimestampedBuddyEvent {
        self.reduce(event, None, now_ms).0
    }

    pub(crate) fn reduce(
        &mut self,
        event: BuddyEvent,
        owner: Owner,
        now_ms: u64,
    ) -> (TimestampedBuddyEvent, bool) {
        self.reduce_presented(event, owner, now_ms, None)
    }

    pub(crate) fn reduce_presented(
        &mut self,
        event: BuddyEvent,
        owner: Owner,
        now_ms: u64,
        tool_kind: Option<ToolKind>,
    ) -> (TimestampedBuddyEvent, bool) {
        self.tick(now_ms);
        self.seq = self.seq.saturating_add(1);
        let stamped = TimestampedBuddyEvent {
            seq: self.seq,
            timestamp_ms: now_ms,
            event: event.clone(),
        };
        let mut publish_event = true;
        let is_express = matches!(event, BuddyEvent::Express { .. });
        match event {
            BuddyEvent::SessionStart {
                session,
                role,
                parent,
                label,
                dcc_type,
                target,
            } => {
                if self.actor_mut(&session).is_none() {
                    let actor = Actor::new(&session, owner, now_ms);
                    if self.pending_spawns.is_empty()
                        && self.last_spawn_at_ms.is_none_or(|last| {
                            now_ms >= last.saturating_add(self.config.spawn_stagger_ms)
                        })
                    {
                        self.sessions.insert(session.clone(), actor);
                        self.last_spawn_at_ms = Some(now_ms);
                    } else {
                        self.pending_spawns.push_back(actor);
                    }
                }
                let actor = self.actor_mut(&session).expect("actor just inserted");
                // The Python player uses a detached restart to clear busy state.
                // Publish the new snapshot without renewing the arrival notice.
                publish_event = !actor.explicit_start
                    || (owner.is_none() && !is_scripted_demo(&session, &label));
                actor.start(owner, role, parent, label, dcc_type, now_ms);
                if let Some(t) = target {
                    actor.bind(owner, t, now_ms);
                }
            }
            BuddyEvent::SessionEnd { session } => {
                publish_event = self
                    .actor_mut(&session)
                    .is_some_and(|actor| actor.release(owner) && actor.work.is_empty());
                if publish_event {
                    self.sessions.remove(&session);
                    self.pending_spawns.retain(|a| a.session != session);
                }
            }
            BuddyEvent::Spotlight { .. } => {}
            update => {
                let session = update.session_id().expect("actor update");
                // Detached producers may report without starting. Managed streams
                // must claim an actor before writing its work, including after EOF/reconnect.
                let fresh_session = self.actor_mut(session).is_none();
                if fresh_session && owner.is_none() {
                    self.sessions
                        .insert(session.to_owned(), Actor::new(session, owner, now_ms));
                    // A standalone cue on a brand-new ID creates a record solely for display.
                    if matches!(update, BuddyEvent::Express { .. })
                        && let Some(actor) = self.actor_mut(session)
                        && let Some(rec) = actor.work.get_mut(&owner)
                    {
                        rec.cue_only = true;
                    }
                }
                if owner.is_none()
                    && let Some(actor) = self.actor_mut(session)
                {
                    actor.ensure_work(None, now_ms);
                }
                let config = self.config;
                let seq = self.seq;
                // A detached idle can be rejected by the v2 priority rules. It
                // must still revoke that producer's earlier dispatch.
                if matches!(update, BuddyEvent::Status { .. })
                    && let Some(rec) = self
                        .actor_mut(session)
                        .and_then(|actor| actor.work.get_mut(&owner))
                {
                    rec.active_tool = None;
                }
                if let Some(actor) = self.actor_mut(session).filter(|actor| {
                    actor.work.get(&owner).is_some_and(|rec| match &update {
                        BuddyEvent::Status { status, .. } => {
                            accepts_status(rec.snapshot.status, *status, owner)
                        }
                        _ => true,
                    })
                }) {
                    let target = match &update {
                        BuddyEvent::Status { target, .. } | BuddyEvent::Orav { target, .. } => {
                            target.as_ref()
                        }
                        BuddyEvent::Interaction { target, .. }
                        | BuddyEvent::Focus { target, .. } => Some(target),
                        // A cue's aim is presentation-only; never bind it to the session target.
                        BuddyEvent::Express { .. } => None,
                        _ => unreachable!(),
                    }
                    .map(|t| actor.bind(owner, t.clone(), now_ms));
                    let rec = actor.work.get_mut(&owner).expect("checked owner");
                    match update {
                        BuddyEvent::Status {
                            status,
                            detail,
                            progress,
                            ..
                        } => {
                            if status == BuddyStatus::Waiting {
                                rec.snapshot.active_interaction = None;
                            }
                            if owner.is_some()
                                && matches!(
                                    status,
                                    BuddyStatus::Idle | BuddyStatus::Done | BuddyStatus::Failed
                                )
                            {
                                rec.snapshot.active_interaction = None;
                                if status == BuddyStatus::Idle {
                                    reset_session_to_idle(&mut rec.snapshot, now_ms);
                                }
                                if status == BuddyStatus::Failed {
                                    // A terminal failure must not keep a prior Verify(ok) badge.
                                    rec.snapshot.orav_phase = None;
                                    rec.snapshot.orav_ok = None;
                                }
                            }
                            apply_status_update(rec, status, detail, progress, now_ms, &config);
                            if matches!(
                                status,
                                BuddyStatus::Busy | BuddyStatus::Search | BuddyStatus::Waiting
                            ) {
                                // Spawn staggering can move the status clock forward. It
                                // cannot extend a producer's actual tool attribution.
                                rec.active_tool = tool_kind.map(|kind| ActiveTool {
                                    kind,
                                    expires_at_ms: now_ms
                                        .saturating_add(DEFAULT_ACTIVE_STATUS_TTL_MS),
                                });
                                rec.phase_superseded = true;
                            }
                            // Only real work-status updates renew the fail-safe deadline.
                            rec.status_updated_at_ms = now_ms;
                            // Real telemetry takes ownership away from a cue-only record.
                            rec.cue_only = false;
                        }
                        BuddyEvent::Interaction { kind, phase, .. } => {
                            rec.snapshot.updated_at_ms = now_ms;
                            match phase {
                                InteractionPhase::Begin | InteractionPhase::Update => {
                                    let started_at_ms = rec
                                        .snapshot
                                        .active_interaction
                                        .as_ref()
                                        .map_or(now_ms, |i| i.started_at_ms);
                                    rec.snapshot.active_interaction = Some(InteractionState {
                                        kind,
                                        phase,
                                        target: target.expect("interaction target"),
                                        started_at_ms,
                                        updated_at_ms: now_ms,
                                    });
                                }
                                InteractionPhase::End | InteractionPhase::Cancel => {
                                    rec.snapshot.active_interaction = None;
                                    if rec
                                        .active_tool
                                        .is_some_and(|tool| tool.kind == ToolKind::Cua)
                                    {
                                        rec.active_tool = None;
                                    }
                                }
                            }
                        }
                        BuddyEvent::Orav {
                            phase, ok, detail, ..
                        } => {
                            rec.snapshot.orav_phase = Some(phase);
                            rec.snapshot.orav_ok = ok;
                            rec.phase_superseded = false;
                            if phase != agent_buddy_protocol::OravPhase::Act {
                                rec.active_tool = None;
                            }
                            if detail.is_some() {
                                rec.snapshot.detail = detail;
                            }
                            rec.snapshot.updated_at_ms = now_ms;
                        }
                        BuddyEvent::Focus { .. } => {
                            rec.snapshot.updated_at_ms = now_ms;
                            rec.focus = target.map(|target| (seq, target));
                        }
                        BuddyEvent::Express {
                            gesture,
                            text,
                            ttl_ms,
                            target: aim,
                            ..
                        } => {
                            // Presentation only: never touch status, work target, or the status
                            // freshness clock. The aim lives on the expression so a point-only
                            // cue cannot replace a window-bound session target.
                            let ttl = if gesture.is_sustained() {
                                ttl_ms.unwrap_or(MAX_EXPRESSION_TTL_MS)
                            } else {
                                ttl_ms.unwrap_or(DEFAULT_EXPRESSION_TTL_MS)
                            };
                            rec.snapshot.expression = Some(ExpressionState {
                                gesture,
                                text: text
                                    .as_deref()
                                    .map(|v| sanitize_expression_text(v, MAX_EXPRESSION_TEXT_CHARS))
                                    .filter(|v| !v.is_empty()),
                                aim,
                                started_at_ms: now_ms,
                                expires_at_ms: now_ms
                                    .saturating_add(ttl.min(MAX_EXPRESSION_TTL_MS)),
                            });
                            // An ordinary session telemetry update promotes a cue-only record.
                            rec.cue_only = false;
                        }
                        _ => unreachable!(),
                    }
                } else {
                    publish_event = self
                        .actor_mut(session)
                        .is_some_and(|actor| actor.work.contains_key(&owner));
                }
            }
        }
        // `Express` is presentation-only and ephemeral. Keep it out of the durable event
        // history so v2 clients that predate expressions can still decode query snapshots:
        // an unknown `express` tag in recent_events otherwise fails the whole snapshot parse.
        let history_event = publish_event && !is_express;
        if history_event && self.config.recent_events_capacity > 0 {
            if self.recent_events.len() >= self.config.recent_events_capacity {
                self.recent_events.pop_front();
            }
            self.recent_events.push_back(stamped.clone());
        }
        // Recent events, session set, and parent/spawn fields all affect the next
        // replan deadline (arrival notice expiry and delayed-child reveal).
        self.refresh_replan_deadline(now_ms);

        (stamped, publish_event)
    }

    /// Record a daemon-owned persistent user hide state with a bounded TTL.
    /// Unlike `YieldOverlay`, this survives caller disconnect.
    pub fn set_user_hidden(&mut self, token: u64, ttl_ms: u64, now_ms: u64) {
        let _ = self.tick(now_ms);
        let ttl = if ttl_ms == 0 {
            DEFAULT_YIELD_TTL_MS
        } else {
            ttl_ms
        };
        self.user_hidden = Some((token, now_ms.saturating_add(ttl)));
        self.seq = self.seq.saturating_add(1);
    }

    /// Release the daemon-owned persistent user hide state.
    /// Matches `token` when non-zero, or unconditionally clears when `token == 0`.
    pub fn clear_user_hidden(&mut self, token: u64, now_ms: u64) -> bool {
        let should_clear = match self.user_hidden {
            Some((current, _)) => token == 0 || current == token,
            None => false,
        };
        let removed = if should_clear {
            self.user_hidden = None;
            true
        } else {
            false
        };
        let _ = self.tick(now_ms);
        if removed {
            self.seq = self.seq.saturating_add(1);
        }
        removed
    }

    /// Record an active `YieldOverlay` lease with fail-safe TTL.
    pub fn request_yield(&mut self, req: &YieldOverlayRequest, now_ms: u64) {
        self.request_yield_for(None, req, now_ms);
    }

    pub(crate) fn request_yield_for(
        &mut self,
        owner: Owner,
        req: &YieldOverlayRequest,
        now_ms: u64,
    ) {
        let _ = self.tick(now_ms);
        let ttl = if req.ttl_ms == 0 {
            DEFAULT_YIELD_TTL_MS
        } else {
            req.ttl_ms
        };
        self.active_yields.insert(
            (owner, req.token),
            YieldLease {
                hwnd: req.hwnd,
                deadline_ms: now_ms.saturating_add(ttl),
            },
        );
        self.seq = self.seq.saturating_add(1);
    }

    /// Release a `YieldOverlay` lease early. Returns `true` if the token existed.
    pub fn restore_yield(&mut self, token: u64, now_ms: u64) -> bool {
        self.restore_yield_for(None, token, now_ms)
    }

    pub(crate) fn restore_yield_for(&mut self, owner: Owner, token: u64, now_ms: u64) -> bool {
        let removed = self.active_yields.remove(&(owner, token)).is_some();
        let _ = self.tick(now_ms);
        if removed {
            self.seq = self.seq.saturating_add(1);
        }
        removed
    }

    /// Produce a [`DaemonSnapshot`] (optionally filtered to one `session`).
    pub fn snapshot(&self, now_ms: u64, filter_session: Option<&str>) -> DaemonSnapshot {
        let sessions: Vec<SessionSnapshot> = self
            .sessions
            .values()
            .filter(|rec| filter_session.is_none_or(|wanted| rec.session == wanted))
            .map(Actor::snapshot)
            .collect();
        let aggregate_status = DaemonSnapshot::compute_aggregate_status(&sessions);

        DaemonSnapshot {
            protocol_version: PROTOCOL_VERSION,
            seq: self.seq,
            timestamp_ms: now_ms,
            yielded: self.is_yielded(),
            aggregate_status,
            active_focus: self
                .sessions
                .values()
                .chain(self.pending_spawns.iter())
                .flat_map(|actor| {
                    actor.work.values().filter_map(move |work| {
                        work.focus
                            .as_ref()
                            .map(|(seq, target)| (*seq, actor, target))
                    })
                })
                .max_by_key(|(seq, _, _)| *seq)
                .and_then(|(_, actor, target)| actor.resolved_target(Some(target))),
            sessions,
            recent_events: self.recent_events.iter().cloned().collect(),
        }
    }

    fn actor_mut(&mut self, session: &str) -> Option<&mut Actor> {
        self.sessions.get_mut(session).or_else(|| {
            self.pending_spawns
                .iter_mut()
                .find(|a| a.session == session)
        })
    }

    pub(crate) fn abandon(&mut self, connection: u64, now: u64) -> bool {
        let before = self.active_yields.len();
        self.active_yields
            .retain(|(owner, _), _| *owner != Some(connection));
        let mut changed = self.active_yields.len() != before;
        let mut keep = |actor: &mut Actor| {
            changed |= actor.release(Some(connection));
            !actor.work.is_empty()
        };
        self.sessions.retain(|_, actor| keep(actor));
        self.pending_spawns.retain_mut(keep);
        if changed {
            self.seq = self.seq.saturating_add(1);
            self.refresh_replan_deadline(now);
        }
        changed
    }
}

/// Match the playback namespace and label from python/agent_buddy/choreo.py.
/// This only affects presentation. Ownership always comes from the connection.
pub(crate) fn is_scripted_demo(session: &str, label: &str) -> bool {
    (label == "Demo" || label.starts_with("Demo · "))
        && session
            .strip_prefix("demo-")
            .and_then(|rest| rest.split_once(':'))
            .is_some_and(|(run, _)| run.len() == 32 && run.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn reset_session_to_idle(snapshot: &mut SessionSnapshot, at_ms: u64) {
    snapshot.status = BuddyStatus::Idle;
    snapshot.progress = None;
    snapshot.detail = None;
    snapshot.orav_phase = None;
    snapshot.orav_ok = None;
    snapshot.active_interaction = None;
    snapshot.updated_at_ms = at_ms;
}

/// Strip control / bidi-override characters and bound an `Express` speech bubble text.
fn sanitize_expression_text(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|character| {
            !character.is_control()
                && !matches!(
                    *character,
                    '\u{2028}'
                        | '\u{2029}'
                        | '\u{200e}'
                        | '\u{200f}'
                        | '\u{202a}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                )
        })
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn accepts_status(current: BuddyStatus, incoming: BuddyStatus, owner: Owner) -> bool {
    match incoming {
        BuddyStatus::Idle => owner.is_some() || current == BuddyStatus::Idle,
        BuddyStatus::Done => current != BuddyStatus::Failed,
        BuddyStatus::Search => current != BuddyStatus::Busy,
        BuddyStatus::Waiting => matches!(
            current,
            BuddyStatus::Idle
                | BuddyStatus::Busy
                | BuddyStatus::Search
                | BuddyStatus::Capture
                | BuddyStatus::Waiting
                | BuddyStatus::Connecting
        ),
        _ => true,
    }
}

fn apply_status_update(
    rec: &mut SessionRecord,
    incoming: BuddyStatus,
    detail: Option<String>,
    progress: Option<f32>,
    now_ms: u64,
    config: &ReducerConfig,
) {
    let clamped_progress = progress
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 1.0));
    rec.snapshot.status = incoming;
    if let Some(d) = detail {
        rec.snapshot.detail = Some(d);
    }
    if clamped_progress.is_some() {
        rec.snapshot.progress = clamped_progress;
    } else if matches!(
        incoming,
        BuddyStatus::Idle | BuddyStatus::Done | BuddyStatus::Failed
    ) {
        rec.snapshot.progress = None;
    }
    rec.snapshot.updated_at_ms = now_ms;
    rec.decay_at_ms = match incoming {
        BuddyStatus::Done => Some(now_ms.saturating_add(config.done_decay_ms)),
        BuddyStatus::Failed => Some(now_ms.saturating_add(config.failed_decay_ms)),
        _ => None,
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_buddy_protocol::{InteractionKind, ScreenPoint};

    #[test]
    fn arrival_notice_expiry_forces_one_republish_even_when_idle() {
        let mut r = BuddyReducer::default();
        r.apply_event(
            BuddyEvent::SessionStart {
                session: "idle-attach".into(),
                role: BuddyRole::Lead,
                parent: None,
                label: "App".into(),
                dcc_type: None,
                target: None,
            },
            1_000,
        );
        assert!(!r.replan_due());

        let deadline = 1_000 + SESSION_ARRIVAL_NOTICE_MS;
        assert!(!r.tick(deadline - 1));
        assert!(!r.replan_due());

        // Crossing the deadline marks one republish pending even though the
        // idle session's observable fields do not change.
        assert!(r.tick(deadline));
        assert!(r.replan_due());
        // A read-only snapshot tick does not clear the sticky flag.
        let _ = r.snapshot(deadline + 100, None);
        assert!(r.replan_due());
        assert!(r.take_replan_due());
        assert!(!r.replan_due());
        assert!(!r.take_replan_due());
    }

    #[test]
    fn child_reveal_deadline_forces_republish_before_notice_expires() {
        // Reviewer case: a desktop director is active and an idle child is
        // dispatched onto a window. The planner hides the child for
        // CHILD_REVEAL_DELAY_MS; with no further events the previous code only
        // scheduled the 3500 ms notice expiry, so the child never rendered its
        // "Connected" notice. A replan must be forced at the reveal boundary.
        // Zero stagger keeps the child's spawn time == `start` for an exact
        // reveal-deadline assertion.
        let config = ReducerConfig {
            spawn_stagger_ms: 0,
            ..ReducerConfig::default()
        };
        let mut r = BuddyReducer::new(config);
        let start = 1_000;
        // Active, targetless desktop director.
        r.apply_event(
            BuddyEvent::SessionStart {
                session: "director".into(),
                role: BuddyRole::Lead,
                parent: None,
                label: "Director".into(),
                dcc_type: None,
                target: None,
            },
            start,
        );
        r.apply_event(
            BuddyEvent::Status {
                session: "director".into(),
                status: BuddyStatus::Search,
                detail: None,
                progress: None,
                target: None,
            },
            start,
        );
        // Idle child on a window, parented to the director.
        r.apply_event(
            BuddyEvent::SessionStart {
                session: "child".into(),
                role: BuddyRole::Rig,
                parent: Some("director".into()),
                label: "Child".into(),
                dcc_type: None,
                target: Some(TargetRef {
                    hwnd: Some(1001),
                    ..Default::default()
                }),
            },
            start,
        );
        let _ = r.take_replan_due(); // consume republish from the events above

        let reveal_at = start + CHILD_REVEAL_DELAY_MS;
        assert!(reveal_at < start + SESSION_ARRIVAL_NOTICE_MS);
        assert!(
            !r.tick(reveal_at - 1),
            "no replan before the reveal boundary"
        );
        assert!(!r.replan_due());
        // Crossing the reveal deadline forces a republish while the arrival
        // notice is still live, so the planner can show the child "Connected".
        assert!(r.tick(reveal_at));
        assert!(r.replan_due());
        assert!(r.take_replan_due());
        assert!(!r.replan_due());
    }

    #[test]
    fn enforces_7_status_priority_and_completion_rules() {
        let mut r = BuddyReducer::default();
        r.apply_event(
            BuddyEvent::SessionStart {
                session: "s1".into(),
                role: BuddyRole::Lead,
                parent: None,
                label: "Lead".into(),
                dcc_type: None,
                target: None,
            },
            100,
        );

        // Busy (3) outranks Search (2), and Search cannot overwrite Busy
        r.apply_event(
            BuddyEvent::Status {
                session: "s1".into(),
                status: BuddyStatus::Busy,
                detail: Some("running".into()),
                progress: Some(1.5), // clamped to 1.0
                target: None,
            },
            110,
        );
        r.apply_event(
            BuddyEvent::Status {
                session: "s1".into(),
                status: BuddyStatus::Search,
                detail: Some("lower priority".into()),
                progress: None,
                target: None,
            },
            120,
        );
        let snap = r.snapshot(120, None);
        assert_eq!(snap.sessions[0].status, BuddyStatus::Busy);
        assert_eq!(snap.sessions[0].progress, Some(1.0));
        assert_eq!(snap.sessions[0].detail.as_deref(), Some("running"));

        // Idle never overwrites active Busy
        r.apply_event(
            BuddyEvent::Status {
                session: "s1".into(),
                status: BuddyStatus::Idle,
                detail: None,
                progress: None,
                target: None,
            },
            130,
        );
        assert_eq!(r.snapshot(130, None).sessions[0].status, BuddyStatus::Busy);

        // Capture (4) and Connecting (5) and Failed (6) supersede lower priorities
        r.apply_event(
            BuddyEvent::Status {
                session: "s1".into(),
                status: BuddyStatus::Capture,
                detail: None,
                progress: None,
                target: None,
            },
            140,
        );
        assert_eq!(
            r.snapshot(140, None).sessions[0].status,
            BuddyStatus::Capture
        );

        r.apply_event(
            BuddyEvent::Status {
                session: "s1".into(),
                status: BuddyStatus::Connecting,
                detail: None,
                progress: None,
                target: None,
            },
            150,
        );
        assert_eq!(
            r.snapshot(150, None).sessions[0].status,
            BuddyStatus::Connecting
        );

        // Done resolves Connecting
        r.apply_event(
            BuddyEvent::Status {
                session: "s1".into(),
                status: BuddyStatus::Done,
                detail: Some("ok".into()),
                progress: None,
                target: None,
            },
            160,
        );
        assert_eq!(r.snapshot(160, None).sessions[0].status, BuddyStatus::Done);

        // Failed supersedes Done and cannot be overwritten by Done
        r.apply_event(
            BuddyEvent::Status {
                session: "s1".into(),
                status: BuddyStatus::Failed,
                detail: Some("err".into()),
                progress: None,
                target: None,
            },
            170,
        );
        r.apply_event(
            BuddyEvent::Status {
                session: "s1".into(),
                status: BuddyStatus::Done,
                detail: None,
                progress: None,
                target: None,
            },
            180,
        );
        assert_eq!(
            r.snapshot(180, None).sessions[0].status,
            BuddyStatus::Failed
        );

        // New active retry (Search/Busy) supersedes Failed
        r.apply_event(
            BuddyEvent::Status {
                session: "s1".into(),
                status: BuddyStatus::Search,
                detail: Some("retry".into()),
                progress: None,
                target: None,
            },
            190,
        );
        assert_eq!(
            r.snapshot(190, None).sessions[0].status,
            BuddyStatus::Search
        );
    }

    #[test]
    fn done_decays_at_2400ms_and_failed_at_6000ms() {
        let mut r = BuddyReducer::default();
        r.apply_event(
            BuddyEvent::Status {
                session: "s1".into(),
                status: BuddyStatus::Done,
                detail: None,
                progress: None,
                target: None,
            },
            1_000,
        );
        assert!(!r.tick(3_399));
        assert_eq!(
            r.snapshot(3_399, None).sessions[0].status,
            BuddyStatus::Done
        );
        assert!(r.tick(3_400));
        assert_eq!(
            r.snapshot(3_400, None).sessions[0].status,
            BuddyStatus::Idle
        );

        r.apply_event(
            BuddyEvent::Status {
                session: "s1".into(),
                status: BuddyStatus::Failed,
                detail: None,
                progress: None,
                target: None,
            },
            5_000,
        );
        assert!(!r.tick(10_999));
        assert_eq!(
            r.snapshot(10_999, None).sessions[0].status,
            BuddyStatus::Failed
        );
        assert!(r.tick(11_000));
        assert_eq!(
            r.snapshot(11_000, None).sessions[0].status,
            BuddyStatus::Idle
        );
    }

    #[test]
    fn enforces_220ms_spawn_stagger_and_preserves_queued_updates() {
        let mut r = BuddyReducer::default();
        for (idx, id) in ["a", "b", "c"].iter().enumerate() {
            r.apply_event(
                BuddyEvent::SessionStart {
                    session: (*id).into(),
                    role: if idx == 0 {
                        BuddyRole::Lead
                    } else {
                        BuddyRole::Rig
                    },
                    parent: None,
                    label: (*id).into(),
                    dcc_type: None,
                    target: None,
                },
                1_000 + idx as u64 * 10,
            );
        }
        // Update queued session "b" while it is still waiting for stagger
        r.apply_event(
            BuddyEvent::Status {
                session: "b".into(),
                status: BuddyStatus::Busy,
                detail: Some("queued work".into()),
                progress: Some(0.4),
                target: None,
            },
            1_030,
        );

        assert_eq!(r.snapshot(1_030, None).sessions.len(), 1);
        assert!(!r.tick(1_219));
        assert_eq!(r.snapshot(1_219, None).sessions.len(), 1);

        // At 1000 + 220 = 1220, "b" releases with its preserved Busy status
        assert!(r.tick(1_220));
        let snap = r.snapshot(1_220, None);
        assert_eq!(snap.sessions.len(), 2);
        let b = snap.sessions.iter().find(|s| s.session == "b").unwrap();
        assert_eq!(b.status, BuddyStatus::Busy);
        assert_eq!(b.role, BuddyRole::Rig);
        assert_eq!(b.detail.as_deref(), Some("queued work"));

        // At 1220 + 220 = 1440, "c" releases
        assert!(r.tick(1_440));
        assert_eq!(r.snapshot(1_440, None).sessions.len(), 3);
    }

    #[test]
    fn matching_tokens_renew_and_expire_only_within_their_owner() {
        let mut r = BuddyReducer::default();
        let request = YieldOverlayRequest {
            hwnd: None,
            token: 7,
            ttl_ms: 100,
            timeout_ms: None,
        };
        r.request_yield_for(Some(1), &request, 0);
        r.request_yield_for(Some(2), &request, 10);
        r.request_yield_for(Some(1), &request, 20);
        assert!(!r.tick(100));
        assert!(r.tick(110));
        assert!(r.is_yielded());
        let seq = r.seq();
        assert!(!r.restore_yield_for(Some(2), 7, 111));
        assert!(!r.restore_yield(7, 112));
        assert_eq!(r.seq(), seq);
        assert!(r.tick(120));
        assert!(!r.is_yielded());
    }

    #[test]
    fn abandoning_an_owner_invalidates_all_its_leases_in_one_revision() {
        let mut r = BuddyReducer::default();
        let mut request = YieldOverlayRequest {
            hwnd: Some(42),
            token: 1,
            ttl_ms: 500,
            timeout_ms: None,
        };
        r.request_yield(&request, 0);
        r.request_yield_for(Some(1), &request, 1);
        r.request_yield_for(Some(2), &request, 2);
        request.token = 2;
        r.request_yield_for(Some(1), &request, 3);
        let seq = r.seq();
        assert!(r.abandon(1, 4));
        assert!(!r.abandon(1, 5));
        assert_eq!(r.seq(), seq + 1);
        assert!(!r.restore_yield_for(Some(1), 1, 6));
        assert!(!r.restore_yield_for(Some(1), 2, 7));
        assert!(r.restore_yield_for(Some(2), 1, 8));
        assert!(r.is_yielded());
        assert!(r.restore_yield(1, 9));
        assert!(!r.is_yielded());
    }

    #[test]
    fn yield_ttl_and_stuck_interaction_expire_deterministically() {
        let mut r = BuddyReducer::default();
        r.apply_event(
            BuddyEvent::SessionStart {
                session: "anim-1".into(),
                role: BuddyRole::Anim,
                parent: None,
                label: "Anim".into(),
                dcc_type: None,
                target: None,
            },
            100,
        );
        assert_eq!(r.role_for_session("anim-1"), BuddyRole::Anim);

        r.apply_event(
            BuddyEvent::Interaction {
                session: "anim-1".into(),
                kind: InteractionKind::Drag {
                    from: ScreenPoint { x: 1.0, y: 2.0 },
                    to: ScreenPoint { x: 3.0, y: 4.0 },
                },
                target: TargetRef::default(),
                phase: InteractionPhase::Begin,
            },
            200,
        );
        assert!(
            r.snapshot(200, None).sessions[0]
                .active_interaction
                .is_some()
        );
        assert!(r.tick(5_200));
        assert!(
            r.snapshot(5_200, None).sessions[0]
                .active_interaction
                .is_none()
        );

        r.request_yield(
            &YieldOverlayRequest {
                hwnd: Some(99),
                token: 7,
                ttl_ms: 500,
                timeout_ms: Some(25),
            },
            6_000,
        );
        assert!(r.is_yielded());
        assert!(!r.tick(6_499));
        assert!(r.is_yielded());
        assert!(r.tick(6_500));
        assert!(!r.is_yielded());
    }

    #[test]
    fn active_workflow_transitions_connecting_and_capture_to_busy_and_aggregates_priority() {
        let mut r = BuddyReducer::default();
        r.apply_event(
            BuddyEvent::Status {
                session: "houdini-1".into(),
                status: BuddyStatus::Capture,
                detail: Some("Viewport observe".into()),
                progress: None,
                target: None,
            },
            100,
        );
        assert_eq!(r.snapshot(100, None).aggregate_status, BuddyStatus::Capture);

        // Capture (4) -> Busy (3) within the same session must succeed!
        r.apply_event(
            BuddyEvent::Status {
                session: "houdini-1".into(),
                status: BuddyStatus::Busy,
                detail: Some("Post-capture VEX cook".into()),
                progress: Some(0.75),
                target: None,
            },
            150,
        );
        let snap = r.snapshot(150, None);
        assert_eq!(snap.sessions[0].status, BuddyStatus::Busy);
        assert_eq!(
            snap.sessions[0].detail.as_deref(),
            Some("Post-capture VEX cook")
        );
        assert_eq!(snap.sessions[0].progress, Some(0.75));
        assert_eq!(snap.aggregate_status, BuddyStatus::Busy);

        // Second session in Connecting (5) promotes cross-session aggregate_status to Connecting (5),
        // then transitioning maya-1 Connecting (5) -> Search (2) returns aggregate_status to Busy (3)!
        r.apply_event(
            BuddyEvent::Status {
                session: "maya-1".into(),
                status: BuddyStatus::Connecting,
                detail: Some("Handshaking".into()),
                progress: None,
                target: None,
            },
            500,
        );
        assert_eq!(
            r.snapshot(500, None).aggregate_status,
            BuddyStatus::Connecting
        );

        r.apply_event(
            BuddyEvent::Status {
                session: "maya-1".into(),
                status: BuddyStatus::Search,
                detail: Some("Inspecting rig".into()),
                progress: None,
                target: None,
            },
            550,
        );
        let snap2 = r.snapshot(550, None);
        assert_eq!(snap2.aggregate_status, BuddyStatus::Busy);
        let maya = snap2
            .sessions
            .iter()
            .find(|s| s.session == "maya-1")
            .unwrap();
        assert_eq!(maya.status, BuddyStatus::Search);
    }

    #[test]
    fn done_decay_and_active_status_ttl_cleanly_reset_session_to_original_idle_state() {
        let mut r = BuddyReducer::default();
        r.apply_event(
            BuddyEvent::SessionStart {
                session: "lead-1".into(),
                role: BuddyRole::Lead,
                parent: None,
                label: "Maya".into(),
                dcc_type: Some("maya".into()),
                target: None,
            },
            100,
        );
        r.apply_event(
            BuddyEvent::Orav {
                session: "lead-1".into(),
                phase: agent_buddy_protocol::OravPhase::Verify,
                ok: Some(true),
                detail: Some("Verified mesh".into()),
                target: None,
            },
            120,
        );
        r.apply_event(
            BuddyEvent::Status {
                session: "lead-1".into(),
                status: BuddyStatus::Done,
                detail: Some("Completed".into()),
                progress: Some(1.0),
                target: None,
            },
            130,
        );
        assert!(r.tick(130 + DEFAULT_DONE_DECAY_MS));
        let s = &r.snapshot(130 + DEFAULT_DONE_DECAY_MS, None).sessions[0];
        assert_eq!(s.status, BuddyStatus::Idle);
        assert_eq!(s.detail, None);
        assert_eq!(s.progress, None);
        assert_eq!(s.orav_phase, None);
        assert_eq!(s.orav_ok, None);

        // Stuck Busy without terminal event resets after DEFAULT_ACTIVE_STATUS_TTL_MS
        r.apply_event(
            BuddyEvent::Status {
                session: "lead-1".into(),
                status: BuddyStatus::Busy,
                detail: Some("Long orphan op".into()),
                progress: Some(0.4),
                target: None,
            },
            5_000,
        );
        assert!(r.tick(5_000 + DEFAULT_ACTIVE_STATUS_TTL_MS));
        let s2 = &r
            .snapshot(5_000 + DEFAULT_ACTIVE_STATUS_TTL_MS, None)
            .sessions[0];
        assert_eq!(s2.status, BuddyStatus::Idle);
        assert_eq!(s2.detail, None);
        assert_eq!(s2.progress, None);
    }
    fn claim(
        r: &mut BuddyReducer,
        id: &str,
        owner: Owner,
        label: &str,
        target: Option<TargetRef>,
        at: u64,
    ) {
        r.reduce(
            BuddyEvent::SessionStart {
                session: id.into(),
                role: BuddyRole::Model,
                label: label.into(),
                parent: None,
                dcc_type: None,
                target,
            },
            owner,
            at,
        );
    }

    #[test]
    fn detached_or_unbound_claims_do_not_spawn_companions() {
        let mut r = BuddyReducer::default();
        for (owner, hwnd) in [(None, Some(11)), (Some(2), None), (Some(3), Some(22))] {
            let target = TargetRef {
                pid: Some(99),
                hwnd,
                ..Default::default()
            };
            let now = owner.unwrap_or(1);
            claim(&mut r, "worker", owner, "Demo", Some(target.clone()), now);
            r.reduce(
                BuddyEvent::Status {
                    session: "worker".into(),
                    status: BuddyStatus::Busy,
                    progress: None,
                    detail: None,
                    target: Some(target),
                },
                owner,
                now + 1,
            );
        }
        let context = r.presentation_context();
        assert!(context.parallel_windows.is_empty());
        let public = r.snapshot(6, None);
        assert!(matches!(
            context.for_overlay(&public),
            std::borrow::Cow::Borrowed(_)
        ));
    }

    #[test]
    fn live_drag_survives_previous_capture_decay_and_releases_on_every_exit() {
        use agent_buddy_protocol::{InteractionKind, ScreenPoint};
        for exit in ["end", "cancel", "disconnect", "timeout"] {
            let mut reducer = BuddyReducer::new(ReducerConfig {
                done_decay_ms: 100,
                interaction_ttl_ms: 350,
                ..Default::default()
            });
            let target = TargetRef {
                hwnd: Some(44),
                ..Default::default()
            };
            claim(
                &mut reducer,
                "artist",
                Some(1),
                "Sculpt",
                Some(target.clone()),
                0,
            );
            reducer.reduce(
                BuddyEvent::Status {
                    session: "artist".into(),
                    status: BuddyStatus::Done,
                    detail: None,
                    progress: None,
                    target: Some(target.clone()),
                },
                Some(1),
                10,
            );
            let drag = |phase| BuddyEvent::Interaction {
                session: "artist".into(),
                kind: InteractionKind::Drag {
                    from: ScreenPoint { x: 20., y: 40. },
                    to: ScreenPoint { x: 60., y: 85. },
                },
                target: target.clone(),
                phase,
            };
            reducer.reduce(drag(InteractionPhase::Begin), Some(1), 20);
            reducer.tick(5_000);
            let snapshot = reducer.snapshot(5_000, None);
            assert_eq!(snapshot.sessions[0].status, BuddyStatus::Idle);
            assert!(snapshot.sessions[0].active_interaction.is_some());
            match exit {
                "disconnect" => {
                    reducer.abandon(1, 5_100);
                }
                "timeout" => {
                    reducer.tick(20 + DEFAULT_ACTIVE_STATUS_TTL_MS);
                }
                other => {
                    let phase = if other == "end" {
                        InteractionPhase::End
                    } else {
                        InteractionPhase::Cancel
                    };
                    reducer.reduce(drag(phase), Some(1), 5_100);
                }
            }
            assert!(
                reducer
                    .snapshot(20 + DEFAULT_ACTIVE_STATUS_TTL_MS, None)
                    .sessions
                    .iter()
                    .all(|s| s.active_interaction.is_none())
            );
        }
    }

    #[test]
    fn parallel_window_activity_splits_only_for_presentation_and_rejoins_on_disconnect() {
        let mut r = BuddyReducer::default();
        let binding = |pid, hwnd| TargetRef {
            pid: Some(pid),
            hwnd: Some(hwnd),
            ..Default::default()
        };
        let work = |id: u64, target: TargetRef, tool: ToolKind, r: &mut BuddyReducer| {
            claim(r, "agent", Some(id), "Artist", Some(target.clone()), id);
            r.reduce_presented(
                BuddyEvent::Status {
                    session: "agent".into(),
                    status: BuddyStatus::Busy,
                    progress: None,
                    detail: Some(format!("owner-{id}")),
                    target: Some(target),
                },
                Some(id),
                id + 1,
                Some(tool),
            );
        };
        work(1, binding(100, 11), ToolKind::Cua, &mut r);
        work(2, binding(100, 11), ToolKind::Cua, &mut r);
        assert!(r.presentation_context().parallel_windows.is_empty());
        work(3, binding(200, 22), ToolKind::Mcp, &mut r);
        let public = r.snapshot(5, None);
        assert_eq!(public.sessions.len(), 1);
        let context = r.presentation_context();
        let allowed = BTreeMap::from([("agent".into(), (200, 22))]);
        assert!(PresentationContext::default().matches_window_scope(&public, &allowed));
        assert!(!context.matches_window_scope(&public, &allowed));
        let overlay = context.for_overlay(&public);
        assert_eq!(overlay.sessions.len(), 2);
        let views = crate::renderer::NativeOverlayRenderer::plan_owned_overlay(
            &overlay,
            &context.owners,
            |_| true,
            |_| None,
        );
        assert_eq!(views[&11].len(), 1);
        assert_eq!(views[&22].len(), 1);
        assert_eq!(context.tools["agent"], ToolKind::Mcp);
        let extra = &context.parallel_windows[0];
        assert_eq!(extra.detail.as_deref(), Some("owner-2"));
        assert_eq!(context.tools[&extra.session], ToolKind::Cua);
        assert!(r.abandon(3, 6));
        let ctx = r.presentation_context();
        assert!(ctx.parallel_windows.is_empty());
        assert_eq!(ctx.tools["agent"], ToolKind::Cua);
        assert_eq!(
            r.snapshot(7, None).sessions[0]
                .target
                .as_ref()
                .unwrap()
                .hwnd,
            Some(11)
        );
    }

    #[test]
    fn tool_lease_follows_the_elected_producer_and_expires_even_when_owned() {
        let mut r = BuddyReducer::default();
        let busy = || BuddyEvent::Status {
            session: "worker".into(),
            status: BuddyStatus::Busy,
            detail: Some("MCP CUA".into()),
            progress: None,
            target: None,
        };
        let selected = |r: &BuddyReducer| r.presentation_context().tools.get("worker").copied();
        claim(&mut r, "worker", Some(1), "First", None, 0);
        claim(&mut r, "worker", Some(2), "Second", None, 1);
        r.reduce_presented(busy(), Some(1), 2, Some(ToolKind::Mcp));
        assert_eq!(selected(&r), Some(ToolKind::Mcp));
        r.reduce(busy(), Some(2), 3);
        assert_eq!(selected(&r), None);
        r.reduce_presented(busy(), Some(2), 4, Some(ToolKind::Cua));
        assert_eq!(selected(&r), Some(ToolKind::Cua));
        assert!(r.abandon(2, 5));
        assert_eq!(selected(&r), Some(ToolKind::Mcp));
        r.reduce(
            BuddyEvent::Express {
                session: "worker".into(),
                gesture: agent_buddy_protocol::BuddyGesture::Think,
                text: Some("mcp".into()),
                ttl_ms: Some(1000),
                target: None,
            },
            Some(1),
            DEFAULT_ACTIVE_STATUS_TTL_MS,
        );
        r.tick_for_query(DEFAULT_ACTIVE_STATUS_TTL_MS + 2);
        assert!(r.take_replan_due());
        assert_eq!(selected(&r), None);
        assert_eq!(
            r.snapshot(13_000, None).sessions[0].status,
            BuddyStatus::Busy
        );
        r.reduce_presented(busy(), Some(1), 14_000, Some(ToolKind::Mcp));
        r.reduce(
            BuddyEvent::Orav {
                session: "worker".into(),
                phase: agent_buddy_protocol::OravPhase::Verify,
                ok: None,
                detail: None,
                target: None,
            },
            Some(1),
            14_001,
        );
        assert_eq!(selected(&r), None);
        r.reduce_presented(busy(), Some(1), 14_002, Some(ToolKind::Cua));
        r.reduce(busy(), Some(1), 14_003);
        assert_eq!(selected(&r), None);
        assert!(r.abandon(1, 14_004));
        assert!(r.presentation_context().tools.is_empty());
    }

    #[test]
    fn queued_actor_cannot_renew_an_expired_tool_when_it_becomes_visible() {
        let mut r = BuddyReducer::new(ReducerConfig {
            spawn_stagger_ms: DEFAULT_ACTIVE_STATUS_TTL_MS + 100,
            ..Default::default()
        });
        claim(&mut r, "first", Some(1), "First", None, 0);
        claim(&mut r, "queued", Some(2), "Queued", None, 1);
        r.reduce_presented(
            BuddyEvent::Status {
                session: "queued".into(),
                status: BuddyStatus::Busy,
                detail: None,
                progress: None,
                target: None,
            },
            Some(2),
            2,
            Some(ToolKind::Mcp),
        );
        r.tick(DEFAULT_ACTIVE_STATUS_TTL_MS + 101);
        assert_eq!(
            r.snapshot(13_000, Some("queued")).sessions[0].status,
            BuddyStatus::Busy
        );
        assert!(r.presentation_context().tools.is_empty());
    }

    #[test]
    fn detached_idle_revokes_a_tool_even_when_v2_retains_busy() {
        let mut r = BuddyReducer::default();
        let status = |status| BuddyEvent::Status {
            session: "worker".into(),
            status,
            detail: None,
            progress: None,
            target: None,
        };
        r.reduce_presented(status(BuddyStatus::Busy), None, 0, Some(ToolKind::Cua));
        assert_eq!(r.presentation_context().tools.len(), 1);
        r.apply_event(status(BuddyStatus::Idle), 1);
        assert!(r.presentation_context().tools.is_empty());
        assert_eq!(r.snapshot(1, None).sessions[0].status, BuddyStatus::Busy);
    }

    #[test]
    fn pending_claim_is_abandoned_before_spawn_stagger_expires() {
        let mut r = BuddyReducer::default();
        claim(&mut r, "active", Some(1), "Active", None, 0);
        claim(&mut r, "queued", Some(2), "Queued", None, 1);
        assert_eq!(r.pending_spawns.len(), 1);
        assert!(r.abandon(2, 2));
        r.tick(1000);
        assert!(r.snapshot(1000, Some("queued")).sessions.is_empty());
        assert_eq!(r.owned_sessions().len(), 1);
    }

    #[test]
    fn detached_demo_reset_does_not_renew_window_arrival() {
        let scoped = "demo-0123456789abcdef0123456789abcdef:paint";
        for (session, label, arrivals) in [
            (scoped, "Demo · Paint", 1),
            (scoped, "Demo", 1),
            (scoped, "Paint", 2),
            ("demo-tool", "Demo", 2),
        ] {
            let mut r = BuddyReducer::default();
            let window = TargetRef {
                pid: Some(22),
                hwnd: Some(33),
                ..Default::default()
            };
            claim(&mut r, session, None, label, Some(window), 100);
            r.apply_event(
                BuddyEvent::Status {
                    session: session.into(),
                    status: BuddyStatus::Busy,
                    detail: None,
                    progress: Some(0.5),
                    target: None,
                },
                2_000,
            );
            claim(&mut r, session, None, label, None, 4_000);
            let snapshot = r.snapshot(4_000, None);
            let actor = &snapshot.sessions[0];
            assert_eq!(actor.status, BuddyStatus::Idle);
            assert_eq!(actor.progress, None);
            assert_eq!(actor.target.as_ref().unwrap().hwnd, Some(33));
            let starts = snapshot
                .recent_events
                .iter()
                .filter(|entry| matches!(entry.event, BuddyEvent::SessionStart { .. }))
                .count();
            assert_eq!(starts, arrivals);
        }
    }

    #[test]
    fn detached_restart_resets_only_its_claim_and_records_a_new_arrival() {
        let mut r = BuddyReducer::default();
        claim(&mut r, "a", Some(1), "Owner", None, 1);
        claim(&mut r, "a", None, "First", None, 2);
        let status = |v| BuddyEvent::Status {
            session: "a".into(),
            status: v,
            detail: Some("work".into()),
            progress: Some(0.5),
            target: None,
        };
        r.reduce(status(BuddyStatus::Busy), Some(1), 3);
        r.reduce(status(BuddyStatus::Capture), None, 4);
        claim(&mut r, "a", None, "Second", None, 5000);
        let snap = r.snapshot(5000, None);
        assert_eq!(snap.sessions[0].label, "Owner");
        assert_eq!(snap.sessions[0].status, BuddyStatus::Busy);
        assert!(
            matches!(&snap.recent_events.last().unwrap().event,BuddyEvent::SessionStart{label,..} if label=="Second")
        );
        r.abandon(1, 5001);
        let s = r.snapshot(5001, None).sessions.remove(0);
        assert_eq!(
            (s.label.as_str(), s.status, s.detail, s.progress),
            ("Second", BuddyStatus::Idle, None, None)
        );
    }

    #[test]
    fn window_and_focus_projection_use_only_unambiguous_live_evidence() {
        let mut r = BuddyReducer::default();
        let target = |hwnd| TargetRef {
            pid: Some(std::process::id()),
            hwnd,
            ..Default::default()
        };
        claim(&mut r, "a", Some(1), "Worker", None, 1);
        r.reduce(
            BuddyEvent::Focus {
                session: "a".into(),
                target: target(None),
            },
            Some(1),
            2,
        );
        r.reduce(
            BuddyEvent::Interaction {
                session: "a".into(),
                kind: InteractionKind::Type { text_len: 1 },
                phase: InteractionPhase::Begin,
                target: target(None),
            },
            Some(1),
            3,
        );
        claim(&mut r, "a", Some(2), "Worker", Some(target(Some(42))), 4);
        let window = |r: &BuddyReducer| {
            let s = r.snapshot(10, None);
            (
                s.active_focus.unwrap().hwnd,
                s.sessions[0].target.as_ref().unwrap().hwnd,
                s.sessions[0]
                    .active_interaction
                    .as_ref()
                    .unwrap()
                    .target
                    .hwnd,
            )
        };
        assert_eq!(window(&r), (Some(42), Some(42), Some(42)));
        claim(&mut r, "a", Some(3), "Worker", Some(target(Some(84))), 5);
        assert_eq!(window(&r), (None, None, None));
        r.abandon(2, 6);
        assert_eq!(window(&r), (Some(84), Some(84), Some(84)));
        r.abandon(3, 7);
        assert_eq!(window(&r), (None, None, None));
    }

    #[test]
    fn dead_target_clears_only_its_own_work_and_allows_rebinding() {
        let mut r = BuddyReducer::default();
        let pid = std::process::id();
        let target = TargetRef {
            pid: Some(pid),
            hwnd: Some(42),
            ..Default::default()
        };
        claim(&mut r, "a", Some(1), "Worker", Some(target.clone()), 0);
        claim(&mut r, "a", Some(2), "Worker", None, 1);
        let status = |status, target| BuddyEvent::Status {
            session: "a".into(),
            status,
            detail: None,
            progress: None,
            target,
        };
        r.reduce(status(BuddyStatus::Busy, None), Some(2), 2);
        r.reduce(status(BuddyStatus::Capture, None), Some(1), 3);
        assert_eq!(r.sessions["a"].work[&Some(2)].tracked_pid, None);
        assert!(r.tick_with_liveness(600, |_| false));
        let s = r.snapshot(600, None).sessions.remove(0);
        assert_eq!((s.status, s.target), (BuddyStatus::Busy, None));
        assert_eq!(r.sessions["a"].work.len(), 2);
        let replacement = TargetRef {
            hwnd: Some(84),
            ..target
        };
        r.reduce(
            status(BuddyStatus::Capture, Some(replacement.clone())),
            Some(1),
            601,
        );
        assert_eq!(r.snapshot(601, None).sessions[0].target, Some(replacement));
    }

    #[test]
    fn express_is_presentation_only_and_expires() {
        use agent_buddy_protocol::BuddyGesture;
        let mut r = BuddyReducer::default();
        r.apply_event(
            BuddyEvent::SessionStart {
                session: "lead".into(),
                role: BuddyRole::Lead,
                parent: None,
                label: "Lead".into(),
                dcc_type: None,
                target: None,
            },
            1_000,
        );
        r.apply_event(
            BuddyEvent::Express {
                session: "lead".into(),
                gesture: BuddyGesture::Wave,
                text: Some("hello".into()),
                ttl_ms: None,
                target: None,
            },
            1_100,
        );
        let s = r.snapshot(1_100, None).sessions.remove(0);
        assert_eq!(
            s.status,
            BuddyStatus::Idle,
            "a cue never changes work status"
        );
        let expr = s.expression.expect("expression recorded");
        assert_eq!(expr.gesture, BuddyGesture::Wave);
        assert_eq!(expr.text.as_deref(), Some("hello"));
        assert_eq!(expr.expires_at_ms, 1_100 + DEFAULT_EXPRESSION_TTL_MS);
        assert!(!r.tick(1_100 + DEFAULT_EXPRESSION_TTL_MS - 1));
        assert!(r.tick(1_100 + DEFAULT_EXPRESSION_TTL_MS));
        assert!(r.take_replan_due(), "expiry forces exactly one replan");
        assert!(
            r.snapshot(1_100 + DEFAULT_EXPRESSION_TTL_MS, None).sessions[0]
                .expression
                .is_none()
        );
    }

    #[test]
    fn point_only_express_keeps_window_bound_target() {
        use agent_buddy_protocol::BuddyGesture;
        let mut r = BuddyReducer::default();
        let target = TargetRef {
            pid: Some(std::process::id()),
            hwnd: Some(42),
            ..Default::default()
        };
        claim(&mut r, "a", Some(1), "Worker", Some(target.clone()), 0);
        let aim = TargetRef {
            pid: None,
            hwnd: None,
            rect: Some(agent_buddy_protocol::ScreenRect {
                x: 0.5,
                y: 0.5,
                width: 0.0,
                height: 0.0,
            }),
            ..Default::default()
        };
        r.reduce(
            BuddyEvent::Express {
                session: "a".into(),
                gesture: BuddyGesture::Wave,
                text: None,
                ttl_ms: None,
                target: Some(aim.clone()),
            },
            Some(1),
            10,
        );
        let s = r.snapshot(10, None).sessions.remove(0);
        assert_eq!(
            s.target,
            Some(target),
            "work target survives a point-only cue"
        );
        assert_eq!(s.expression.unwrap().aim, Some(aim), "aim kept on the cue");
    }

    #[test]
    fn cue_only_session_is_reaped_on_expiry() {
        use agent_buddy_protocol::BuddyGesture;
        let mut r = BuddyReducer::default();
        r.apply_event(
            BuddyEvent::Express {
                session: "cue".into(),
                gesture: BuddyGesture::Wave,
                text: None,
                ttl_ms: Some(500),
                target: None,
            },
            0,
        );
        assert_eq!(r.snapshot(0, None).sessions.len(), 1);
        // Real telemetry takes ownership before expiry, so the record must survive.
        r.apply_event(
            BuddyEvent::Status {
                session: "cue".into(),
                status: BuddyStatus::Busy,
                detail: None,
                progress: None,
                target: None,
            },
            100,
        );
        assert!(r.tick(600));
        assert_eq!(
            r.snapshot(600, None).sessions.len(),
            1,
            "owned session retained"
        );
    }

    #[test]
    fn cue_does_not_renew_active_status_deadline() {
        use agent_buddy_protocol::BuddyGesture;
        let mut r = BuddyReducer::default();
        claim(&mut r, "a", None, "Lead", None, 0);
        r.reduce(
            BuddyEvent::Status {
                session: "a".into(),
                status: BuddyStatus::Busy,
                detail: None,
                progress: None,
                target: None,
            },
            None,
            0,
        );
        // A cue long after the status must not keep stale Busy alive.
        r.reduce(
            BuddyEvent::Express {
                session: "a".into(),
                gesture: BuddyGesture::Wave,
                text: None,
                ttl_ms: None,
                target: None,
            },
            None,
            11_000,
        );
        assert!(r.tick(DEFAULT_ACTIVE_STATUS_TTL_MS + 1));
        assert_eq!(
            r.snapshot(DEFAULT_ACTIVE_STATUS_TTL_MS + 1, None).sessions[0].status,
            BuddyStatus::Idle
        );
    }

    #[test]
    fn detached_cue_is_visible_over_managed_busy_claim() {
        use agent_buddy_protocol::BuddyGesture;
        let mut r = BuddyReducer::default();
        // Managed connection reports Busy.
        claim(&mut r, "a", Some(1), "Worker", None, 0);
        r.reduce(
            BuddyEvent::Status {
                session: "a".into(),
                status: BuddyStatus::Busy,
                detail: None,
                progress: None,
                target: None,
            },
            Some(1),
            10,
        );
        // Detached CLI sends an Express for the same session.
        r.apply_event(
            BuddyEvent::Express {
                session: "a".into(),
                gesture: BuddyGesture::Wave,
                text: None,
                ttl_ms: None,
                target: None,
            },
            20,
        );
        let snap = r.snapshot(20, None);
        let session = &snap.sessions[0];
        assert_eq!(session.status, BuddyStatus::Busy, "work status unchanged");
        assert!(
            session.expression.is_some(),
            "presentation cue from another claim must be projected"
        );
    }

    #[test]
    fn express_stays_out_of_recent_events() {
        use agent_buddy_protocol::BuddyGesture;
        let mut r = BuddyReducer::default();
        r.apply_event(
            BuddyEvent::Express {
                session: "lead".into(),
                gesture: BuddyGesture::Wave,
                text: None,
                ttl_ms: None,
                target: None,
            },
            10,
        );
        assert!(
            r.snapshot(10, None)
                .recent_events
                .iter()
                .all(|entry| !matches!(entry.event, BuddyEvent::Express { .. })),
            "expressive cue must not pollute v2 query history"
        );
    }

    #[test]
    fn waiting_accepts_idle_and_clears_active_interaction() {
        use agent_buddy_protocol::{InteractionKind, InteractionPhase, ScreenPoint, TargetRef};

        let mut r = BuddyReducer::default();
        r.apply_event(
            BuddyEvent::SessionStart {
                session: "s".into(),
                role: BuddyRole::Lead,
                label: "Lead".into(),
                parent: None,
                dcc_type: None,
                target: None,
            },
            10,
        );
        // Idle session can enter Waiting directly.
        r.apply_event(
            BuddyEvent::Status {
                session: "s".into(),
                status: BuddyStatus::Waiting,
                detail: Some("Waiting for human".into()),
                progress: None,
                target: None,
            },
            20,
        );
        assert_eq!(
            r.snapshot(20, None).sessions[0].status,
            BuddyStatus::Waiting
        );

        // Owned and detached Waiting updates clear any prior active interaction.
        for owner in [None, Some(1u64)] {
            let mut r = BuddyReducer::default();
            r.reduce(
                BuddyEvent::SessionStart {
                    session: "s".into(),
                    role: BuddyRole::Lead,
                    label: "Lead".into(),
                    parent: None,
                    dcc_type: None,
                    target: None,
                },
                owner,
                10,
            );
            r.reduce(
                BuddyEvent::Status {
                    session: "s".into(),
                    status: BuddyStatus::Busy,
                    detail: None,
                    progress: None,
                    target: None,
                },
                owner,
                20,
            );
            r.reduce(
                BuddyEvent::Interaction {
                    session: "s".into(),
                    kind: InteractionKind::Drag {
                        from: ScreenPoint { x: 0.1, y: 0.1 },
                        to: ScreenPoint { x: 0.5, y: 0.5 },
                    },
                    target: TargetRef::default(),
                    phase: InteractionPhase::Begin,
                },
                owner,
                30,
            );
            assert!(
                r.snapshot(30, None).sessions[0]
                    .active_interaction
                    .is_some()
            );
            r.reduce(
                BuddyEvent::Status {
                    session: "s".into(),
                    status: BuddyStatus::Waiting,
                    detail: None,
                    progress: None,
                    target: None,
                },
                owner,
                40,
            );
            let snap = &r.snapshot(40, None).sessions[0];
            assert_eq!(snap.status, BuddyStatus::Waiting);
            assert!(
                snap.active_interaction.is_none(),
                "Waiting must clear prior active_interaction for owner={owner:?}"
            );
        }
    }
}
