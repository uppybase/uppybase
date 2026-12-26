// The contract between the automations backend (src/automations, handlers) and the pages under
// resources/js/pages/automations. Rust serializes exactly these shapes; change both sides together.

import type { ChannelKind, MonitorKind } from '@/types';
import type { TagColor } from '@/types/tags';

// ---------------------------------------------------------------------------------------------
// The graph a flow version stores
// ---------------------------------------------------------------------------------------------

export type NodeCategory = 'trigger' | 'logic' | 'action';

export type TriggerType =
    | 'trigger.monitor_down'
    | 'trigger.monitor_up'
    | 'trigger.certificate_expiring'
    | 'trigger.certificate_renewed'
    | ServiceTriggerType;

export type ServiceTriggerType =
    | 'trigger.service_down'
    | 'trigger.service_up'
    | 'trigger.service_degraded'
    | 'trigger.service_at_risk';

export type LogicType = 'logic.condition' | 'logic.delay' | 'logic.wait_for_resolve';

export type ActionType = 'action.notify' | 'action.notify_alerted' | 'action.remind' | 'action.notify_subscribers';

export type NodeType = TriggerType | LogicType | ActionType;

/** Which monitors or services a trigger listens to. Several ids match any of them. */
export type Scope =
    | { kind: 'all' }
    | { kind: 'monitor'; ids: string[] }
    | { kind: 'group'; ids: string[] }
    | { kind: 'tag'; ids: string[] }
    | { kind: 'environment'; ids: string[] }
    /** On a trigger about monitors: the monitors that play a role in these services. */
    | { kind: 'service'; ids: string[] };

/** Where a notify or remind node sends: chosen channels, or the channels set on the monitor itself (for a service: on its monitors). */
export type Targets = { kind: 'channels'; channel_ids: string[] } | { kind: 'monitor_channels' };

/** Optional override of the standard text. `{{ monitor.name }}`-style variables from the trigger's catalog entry. */
export interface MessageOverride {
    title: string | null;
    body: string | null;
}

export type ConditionField =
    | 'monitor'
    | 'group'
    | 'tag'
    | 'environment'
    | 'service'
    | 'monitor_kind'
    | 'down_for_seconds';

export type ConditionOperator = 'in' | 'not_in' | 'gte' | 'lte';

export interface ConditionRule {
    field: ConditionField;
    operator: ConditionOperator;
    /** Ids or monitor kinds for `in`/`not_in`; a number of seconds for `gte`/`lte`. */
    value: string[] | number;
}

export interface NodeConfigs {
    'trigger.monitor_down': { scope: Scope };
    'trigger.monitor_up': { scope: Scope };
    'trigger.certificate_expiring': { scope: Scope };
    'trigger.certificate_renewed': { scope: Scope };
    'trigger.service_down': { scope: Scope };
    'trigger.service_up': { scope: Scope };
    'trigger.service_degraded': { scope: Scope };
    'trigger.service_at_risk': { scope: Scope };
    'logic.condition': { match: 'all' | 'any'; rules: ConditionRule[] };
    'logic.delay': { seconds: number };
    /** Waits until the incident resolves or `timeout_seconds` passes. */
    'logic.wait_for_resolve': { timeout_seconds: number };
    'action.notify': { targets: Targets; message: MessageOverride | null };
    /** Sends to every channel this incident already reached (from alert_deliveries). */
    'action.notify_alerted': { message: MessageOverride | null };
    /**
     * Sends to the targets every `interval_seconds` until the incident resolves, at most `max_times` (null = no limit).
     * `interval_seconds: null` follows each monitor's own reminder setting; a monitor without one gets no reminders.
     */
    'action.remind': {
        targets: Targets;
        interval_seconds: number | null;
        max_times: number | null;
        message: MessageOverride | null;
    };
    /** The status pages that show the outage email their subscribers; the page decides what is said. */
    'action.notify_subscribers': Record<string, never>;
}

export interface GraphNode<T extends NodeType = NodeType> {
    /** Stable within a flow, such as `n_k3f9`; step names in the durable run derive from it, so it never changes. */
    id: string;
    type: T;
    /** The config version of this node type. */
    version: number;
    config: NodeConfigs[T];
    position: { x: number; y: number };
}

export interface GraphEdge {
    id: string;
    source: string;
    /** One of the source node type's handle ids, such as `next`, `true`, `resolved`. */
    source_handle: string;
    target: string;
}

export interface Graph {
    schema: 1;
    nodes: GraphNode[];
    edges: GraphEdge[];
}

// ---------------------------------------------------------------------------------------------
// The catalog the editor gets from the server
// ---------------------------------------------------------------------------------------------

export interface HandleDefinition {
    /** `next`, `true`, `false`, `resolved`, `timeout`, `failed`, `done`. Labels: `automations.handles.<id>`. */
    id: string;
    /** Whether the handle should be drawn as the main path (others render quieter). */
    primary: boolean;
}

export interface VariableDefinition {
    /** Such as `monitor.name`; written as `{{ monitor.name }}` in a message. */
    path: string;
    /** An example value for previews, such as `Shop API`. */
    example: string;
}

export interface NodeDefinition {
    type: NodeType;
    category: NodeCategory;
    version: number;
    /** Empty for nodes that end a path. */
    handles: HandleDefinition[];
    /** What a new node starts with. */
    default_config: NodeConfigs[NodeType];
    /** Variables a message may use; only set on triggers, and valid for every node downstream. */
    variables: VariableDefinition[];
    /** Node types this node may follow; empty means any non-trigger position. */
    allowed_after: NodeCategory[];
}

// ---------------------------------------------------------------------------------------------
// Flows, versions, runs
// ---------------------------------------------------------------------------------------------

export type FlowOrigin = 'custom' | 'rule' | 'default' | 'template';

export type RunStatus = 'running' | 'waiting' | 'completed' | 'failed' | 'cancelled';

export type StepStatus = 'succeeded' | 'skipped' | 'failed' | 'waiting';

export interface MonitorRef {
    id: string;
    name: string;
}

export interface ServiceRef {
    id: string;
    name: string;
}

export interface RunSummary {
    id: string;
    flow_version_number: number;
    mode: 'live' | 'test';
    status: RunStatus;
    /** The trigger the event fires, such as `trigger.monitor_down`. */
    event_type: TriggerType;
    /** Null when the event is about a service, as `service` is when it is about a monitor. */
    monitor: MonitorRef | null;
    service: ServiceRef | null;
    incident_id: string | null;
    /** Such as `resolved` when a run was cancelled because its incident recovered. */
    reason: string | null;
    error: string | null;
    started_at: string;
    finished_at: string | null;
}

/** `queued` is handed to the queue and not delivered yet. */
export type DeliveryStatus = 'queued' | 'sent' | 'failed' | 'held';

/** Where one channel's alert from a step stands now. */
export interface StepDelivery {
    channel: string;
    status: DeliveryStatus;
    error: string | null;
    /** The channel that could not deliver the alert, when this delivery went to its backup. */
    backup_for: string | null;
}

export interface RunStep {
    node_id: string;
    status: StepStatus;
    /** The handle the step left by. */
    handle: string | null;
    /**
     * A short summary for the trace panel, such as `{ "sent_to": ["Ops Slack"] }` or `{ "would_send_to": [...] }` in a test.
     * Alerts kept back by a limit appear as `{ "held": ["Ops mail"], "held_by": "channel_limit" | "flow_limit" | "global_limit" }`.
     */
    output: Record<string, unknown> | null;
    error: string | null;
    started_at: string;
    finished_at: string | null;
    /** The latest delivery per channel in a live run; held alerts are in `output` instead. */
    deliveries: StepDelivery[];
}

export interface RunTrace {
    run: RunSummary;
    steps: RunStep[];
}

export interface AutomationSummary {
    id: string;
    name: string;
    description: string | null;
    enabled: boolean;
    origin: FlowOrigin;
    /** The published (or else draft) trigger, for the list. */
    trigger_type: TriggerType | null;
    scope: Scope | null;
    /** The names behind `scope.ids`, in the same order, so the list can say "Tag: production" without the options. */
    scope_labels: string[];
    published_version: number | null;
    has_unpublished_changes: boolean;
    last_run: RunSummary | null;
    runs_last_7_days: number;
    updated_at: string;
}

export interface Automation {
    id: string;
    name: string;
    description: string | null;
    enabled: boolean;
    origin: FlowOrigin;
    /** Alerts one run may send before further ones are held; null = no limit. */
    max_alerts_per_run: number | null;
    /** Runs this flow may start per hour; events beyond it are recorded as runs cancelled with reason `flow_limit`. null = no limit. */
    max_runs_per_hour: number | null;
}

export interface FlowVersion {
    id: string;
    number: number;
    graph: Graph;
    /**
     * Stop runs when their incident resolves, unless a node waits with a connected `resolved` handle.
     * Versioned like the graph: saved with the draft, live once published, and a run keeps the value
     * of the version it started on.
     */
    stop_on_resolve: boolean;
    published_at: string | null;
    published_by: string | null;
}

export interface VersionSummary {
    id: string;
    number: number;
    published_at: string;
    published_by: string | null;
}

export interface GraphIssue {
    node_id: string | null;
    edge_id: string | null;
    /** Such as `cycle`, `unreachable`, `missing_targets`, `unknown_variable`, `no_trigger`. Text: `automations.issues.<code>`. */
    code: string;
    /** Extra detail for the text, such as the variable name. */
    params: Record<string, string | number>;
}

/** A recent real event, offered for test runs and message previews. */
export interface EventSample {
    id: string;
    /** The trigger the event fires, such as `trigger.monitor_down`; test runs send it back as `event_type`. */
    type: TriggerType;
    /** Null when the event is about a service, as `service` is when it is about a monitor. */
    monitor: MonitorRef | null;
    service: ServiceRef | null;
    occurred_at: string;
    /** Values for the trigger's variables, keyed by path. */
    variables: Record<string, string>;
}

export interface EditorOptions {
    channels: { id: string; name: string; kind: ChannelKind; enabled: boolean }[];
    monitors: { id: string; name: string; kind: MonitorKind }[];
    groups: { id: string; name: string }[];
    tags: { id: string; name: string; color: TagColor }[];
    environments: { id: string; name: string; color: TagColor }[];
    services: { id: string; name: string }[];
    samples: EventSample[];
}

export type TemplateKey =
    | 'blank'
    | 'down_and_up'
    | 'remind_until_resolved'
    | 'escalate_after'
    | 'certificate_expiring'
    | 'service_down_and_up';

// ---------------------------------------------------------------------------------------------
// Page props
// ---------------------------------------------------------------------------------------------

/** automations/Index */
export interface IndexProps {
    automations: AutomationSummary[];
    /** Enabled, unpaused monitors that no enabled automation alerts for. */
    silent_monitors: MonitorRef[];
}

/** automations/Create: pick a template, a quick rule or a blank canvas. */
export interface CreateProps {
    templates: { key: TemplateKey; graph: Graph }[];
    catalog: NodeDefinition[];
}

/** automations/Edit: the canvas editor. */
export interface EditProps {
    automation: Automation;
    /** The draft the editor saves to; created from the published version when missing. */
    draft: FlowVersion;
    published: FlowVersion | null;
    versions: VersionSummary[];
    catalog: NodeDefinition[];
    options: EditorOptions;
    /** Problems in the draft; publishing is refused while any exist. */
    issues: GraphIssue[];
    /** The trace of the test run just made, flashed once after POST test-runs. */
    test_run: RunTrace | null;
    recent_runs: RunSummary[];
}

/** automations/runs/Index */
export interface RunsIndexProps {
    automation: { id: string; name: string };
    runs: RunSummary[];
}

/** automations/runs/Show: the graph read-only with the path the run took. */
export interface RunShowProps {
    automation: { id: string; name: string };
    version: FlowVersion;
    trace: RunTrace;
    catalog: NodeDefinition[];
    options: EditorOptions;
}

/** A quick rule: a form that saves as a flow with origin `rule`. */
export interface RuleForm {
    name: string;
    scope: Scope;
    targets: Targets;
    /** Wait this long before the first alert; 0 sends at once. */
    delay_seconds: number;
    /** null turns reminders off. */
    remind_every_seconds: number | null;
    remind_max: number | null;
    /** Also send a recovery message to the channels that were alerted. */
    notify_recovery: boolean;
    /** Still down after `after_seconds`: also send to these targets. */
    escalate: { after_seconds: number; targets: Targets } | null;
}

/** automations/rules/Create and automations/rules/Edit */
export interface RuleProps {
    automation: { id: string; name: string } | null;
    rule: RuleForm;
    options: EditorOptions;
}

// ---------------------------------------------------------------------------------------------
// Alerting limits (settings/Alerting)
// ---------------------------------------------------------------------------------------------

export type HoldReason = 'channel_limit' | 'flow_limit' | 'global_limit';

/** The install-wide brake: past it every alert is held, admins get one mail, and channels a summary. */
export interface AlertingSettings {
    /** null = no install-wide limit. */
    max_alerts_per_hour: number | null;
}

/** settings/Alerting */
export interface AlertingProps {
    settings: AlertingSettings;
    usage: {
        /** Alerts sent in the last hour, across all channels. */
        sent_last_hour: number;
        /** Alerts held by any limit in the last 24 hours. */
        held_last_day: { channel_limit: number; flow_limit: number; global_limit: number };
        /** When the install-wide limit was last reached in the current hour, else null. */
        tripped_at: string | null;
    };
    /** Per-channel limits at a glance, linking to each channel's form. */
    channels: {
        id: string;
        name: string;
        kind: import('@/types').ChannelKind;
        rate_limit: import('@/types').ChannelRateLimit | null;
        retry_attempts: number;
        /** The name of the channel a failed alert goes to instead, if any. */
        backup: string | null;
    }[];
}
