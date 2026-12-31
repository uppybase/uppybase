import type { Clock } from '@/lib/format';
import type { PublicMaintenance } from '@/types/maintenance';
import type { ServiceStatus } from '@/types/services';

export type Role = 'admin' | 'viewer';

export type StartPage = 'dashboard' | 'monitors' | 'services' | 'incidents';

export interface AuthUser {
    id: string;
    name: string;
    email: string;
    role: Role;
    /** The time zone times are shown in; absent or `null` follows the device. */
    timezone?: string | null;
    clock?: Clock;
    /** Where signing in leads. */
    start_page?: StartPage;
    /** Only on the Team page; whether two-factor authentication is on. */
    two_factor_confirmed_at?: string | null;
}

export interface Invitation {
    id: string;
    email: string;
    role: Role;
    expires_at: string;
}

export interface Installation {
    role: 'active' | 'standby' | 'retired';
    /** Where the installation went, on a retired server. */
    moved_to: string | null;
    /** Where a server that stands by got its copy, when a move brought it. */
    copies_from: string | null;
}

export interface SharedProps {
    name: string;
    /** The running release, such as 0.2.0. */
    version: string;
    auth: { user: AuthUser | null };
    /** What this server does with its data; `null` for visitors who are not signed in. */
    installation: Installation | null;
    status: string | null;
    [key: string]: unknown;
}

export type MonitorStatus = 'pending' | 'up' | 'down';

/** A monitor's customer, project or product; a monitor sits in at most one. */
export interface MonitorGroup {
    id: string;
    name: string;
}

/** Where a monitored service runs, such as Production; a monitor has at most one. */
export interface MonitorEnvironment {
    id: string;
    name: string;
    color: import('@/types/tags').TagColor;
}

export type MonitorKind = 'http' | 'tcp' | 'ping' | 'dns' | 'certificate' | 'domain' | 'push';

export interface Bucket {
    /** Unix seconds at which the bucket starts. */
    starts_at: number;
    checks: number;
    failures: number;
    avg_response_ms: number | null;
    min_response_ms: number | null;
    max_response_ms: number | null;
}

/** Checks, failures and average response time of one stretch of a history, for lists that hold thousands of them. */
export type Slice = [checks: number, failures: number, avg_response_ms: number | null];

/** What the overview shows of a monitor that only changes when someone edits it. */
/** The tool that keeps a record, and which of its configurations does. */
export interface ManagedBy {
    tool: string;
    scope: string | null;
}

export type MonitorListing = Pick<
    MonitorSummary,
    'id' | 'name' | 'kind' | 'target' | 'tags' | 'group' | 'environment' | 'service'
> & { managed_by: ManagedBy | null };

export interface MonitorSummary {
    id: string;
    name: string;
    kind: MonitorKind;
    target: string | null;
    status: MonitorStatus;
    paused: boolean;
    maintenance: boolean;
    /** Up, but the latest check was slower than `degraded_after_ms`. */
    degraded: boolean;
    degraded_after_ms: number | null;
    /** When the certificate of an HTTPS monitor's host runs out, as of the latest check. */
    certificate_expires_at: string | null;
    /** Alerts once the certificate has fewer than this many days left. */
    certificate_warning_days: number | null;
    last_checked_at: string | null;
    status_changed_at: string | null;
    interval_seconds: number;
    checks: number;
    failures: number;
    uptime: number | null;
    avg_response_ms: number | null;
    buckets: Bucket[];
    tags: import('@/types/tags').Tag[];
    group: MonitorGroup | null;
    environment: MonitorEnvironment | null;
    /** The service the monitor plays a role in. */
    service: { id: string; name: string } | null;
}

export type HttpMethod = 'GET' | 'HEAD' | 'POST' | 'PUT' | 'PATCH' | 'DELETE';

export type HttpAuthType = 'basic' | 'bearer';

export type JsonOperator = 'equals' | 'not_equals' | 'contains' | 'greater_than' | 'less_than';

export interface HttpHeader {
    name: string;
    value: string;
}

export type DnsRecordType = 'A' | 'AAAA' | 'CNAME' | 'MX' | 'NS' | 'TXT';

/** The flat shape the monitor form sends; fields that don't apply to the chosen kind stay empty. */
export interface MonitorFormData {
    id?: string;
    name: string;
    kind: MonitorKind;
    interval_seconds: number | '';
    timeout_seconds: number | '';
    retries: number | '';
    retry_interval_seconds?: number | '' | null;
    reminder_minutes?: number | '' | null;
    degraded_after_ms?: number | '' | null;
    certificate_warning_days?: number | '' | null;
    /** Set when the job behind a push monitor runs at set moments instead of once every interval. */
    cron_expression?: string | null;
    cron_timezone?: string | null;
    /** How late the job behind a push monitor may be. */
    grace_seconds?: number | '' | null;
    /** How long the job may take after it reported its start; empty allows it the grace period. */
    max_run_seconds?: number | '' | null;
    /** After how many failures in a row a push monitor alerts; the other kinds have `retries`. */
    alert_after?: number | '' | null;
    /** Up while the check fails, for something that should stay unreachable. */
    inverted?: boolean | null;
    url?: string | null;
    method?: HttpMethod | null;
    headers?: HttpHeader[] | null;
    body?: string | null;
    /** `null` sends no credentials. */
    auth_type?: HttpAuthType | null;
    auth_username?: string | null;
    auth_password?: string | null;
    auth_token?: string | null;
    /** Codes and ranges separated by commas, such as `200-299, 401`. */
    accepted_statuses?: string | null;
    ignore_tls_errors?: boolean | null;
    /** Empty follows up to ten redirects, zero follows none. */
    max_redirects?: number | '' | null;
    keyword?: string | null;
    keyword_absent?: boolean | null;
    json_path?: string | null;
    json_operator?: JsonOperator | null;
    json_value?: string | null;
    host?: string | null;
    port?: number | '' | null;
    record_type?: DnsRecordType | null;
    expected?: string | null;
    min_days_remaining?: number | '' | null;
    tags: import('@/types/tags').TagChoice[];
    /** By name; a name nobody used before creates the group. */
    group: string | null;
    environment: string | null;
    alert_all_channels: boolean;
    notification_channel_ids: string[];
}

export type Range = '24h' | '7d' | '30d';

export interface CheckResult {
    id: string;
    up: boolean;
    response_time_ms: number | null;
    message: string | null;
    /** How long the job behind a push monitor took. */
    run_ms: number | null;
    /** What a failed HTTP check got back: the status line and the start of the body. For a push monitor, the end of
     *  what its job printed; only admins get that. */
    response: string | null;
    status_code: number | null;
    /** Looking the host up, connecting and the TLS handshake of an HTTP check, measured next to the request. */
    dns_ms: number | null;
    connect_ms: number | null;
    tls_ms: number | null;
    /** Passed, but slower than the monitor's threshold. */
    degraded: boolean;
    checked_at: string;
}

/** How a monitor's passing checks were spread over a period, and where their time went on average. */
export interface Timings {
    p50_ms: number | null;
    p95_ms: number | null;
    p99_ms: number | null;
    dns_ms: number | null;
    connect_ms: number | null;
    tls_ms: number | null;
    request_ms: number | null;
}

/** The checks that fell in the bucket, or the stretch of buckets, picked in the chart. */
export interface SelectedBucket {
    /** Unix seconds at which the first bucket starts. */
    starts_at: number;
    /** Unix seconds at which the last bucket ends. */
    ends_at: number;
    results: CheckResult[];
}

/** What a person can say about a service that its monitors do not see. */
export type ReportedStatus = 'degraded' | 'down';

/** One stretch of downtime; still going on while `resolved_at` is null. */
export interface Incident {
    id: string;
    cause: string | null;
    started_at: string;
    resolved_at: string | null;
}

/** An incident together with the monitor or the service it happened to; the other one is null. */
export interface IncidentSummary extends Incident {
    /** How bad it is according to whoever reported it; null when the checks opened it. */
    reported_as: ReportedStatus | null;
    reported_by: string | null;
    /** Whether it is open because someone says so, which they can take back. */
    can_close: boolean;
    monitor: Pick<MonitorSummary, 'id' | 'name' | 'kind' | 'target' | 'paused'> | null;
    service: { id: string; name: string } | null;
}

/** One step in the story of an incident, oldest first. */
export type TimelineStep =
    | { kind: 'failed_check'; at: string; message: string | null; first: boolean }
    | { kind: 'down'; at: string; cause: string | null }
    /** Only in a service incident: someone opened it, or wrote about it. */
    | { kind: 'reported'; at: string; by: string | null; status: ReportedStatus }
    | { kind: 'update'; at: string; id: string; author: string | null; body: string; public: boolean }
    | {
          kind: 'alert';
          at: string;
          event: string;
          channel_name: string;
          channel_kind: ChannelKind;
          alert: 'alert' | 'reminder' | 'recovery' | 'escalation' | 'last_reminder';
          status: 'queued' | 'sent' | 'failed' | 'held';
          /** Why the channel could not be reached; only admins get it. */
          error: string | null;
      }
    | { kind: 'recovered'; at: string }
    /** Only in a service incident: one of its monitors went down or came back. */
    | {
          kind: 'monitor';
          at: string;
          incident_id: string;
          name: string;
          recovered: boolean;
          cause: string | null;
      }
    /** Only in a service incident: another service was dragged along, or no longer is. */
    | {
          kind: 'affected';
          at: string;
          service: { id: string; name: string };
          status: 'down' | 'degraded';
          ended: boolean;
      };

/** What a push monitor expects of its job, and how that stands now. */
export interface PushSettings {
    /** Null when the job is expected once every interval. */
    schedule: { expression: string; timezone: string } | null;
    grace_seconds: number;
    max_run_seconds: number;
    /** When the job should report next, before the grace period. */
    expected_at: string | null;
    /** Set while the job says it is running. */
    run_started_at: string | null;
}

export interface MonitorSettings {
    timeout_seconds: number;
    retries: number;
    inverted: boolean;
    /** Null for every kind but push. */
    push: PushSettings | null;
    created_at: string;
}

export type ChannelKind =
    | 'email'
    | 'slack'
    | 'discord'
    | 'telegram'
    | 'teams'
    | 'ntfy'
    | 'pagerduty'
    | 'webhook'
    | 'gotify'
    | 'mattermost'
    | 'google_chat'
    | 'pushover'
    | 'matrix'
    | 'apprise';

/** At most `count` alerts per `window_seconds` on one channel; the rest are held and summed up once the window ends. */
export interface ChannelRateLimit {
    count: number;
    window_seconds: number;
}

export interface Channel {
    id: string;
    name: string;
    kind: ChannelKind;
    enabled: boolean;
    /** null holds nothing back on this channel. */
    rate_limit: ChannelRateLimit | null;
    /** How often one alert is tried before it counts as failed, 1 to 5. */
    retry_attempts: number;
    backup_channel_id: string | null;
    /** Alerts by email with no backup outside email. */
    needs_backup: boolean;
    /** Only on the list of channels. */
    managed_by?: ManagedBy | null;
}

/** The flat shape the channel form sends; fields that don't apply to the chosen kind stay empty. */
export interface ChannelFormData {
    id?: string;
    name: string;
    kind: ChannelKind;
    enabled: boolean;
    to?: string | null;
    webhook_url?: string | null;
    url?: string | null;
    bot_token?: string | null;
    chat_id?: string | null;
    topic?: string | null;
    access_token?: string | null;
    routing_key?: string | null;
    user_key?: string | null;
    device?: string | null;
    /** Whether Pushover repeats an outage until someone confirms it. */
    emergency?: boolean;
    homeserver?: string | null;
    room_id?: string | null;
    config_key?: string | null;
    tags?: string | null;
    username?: string | null;
    password?: string | null;
    rate_limit: ChannelRateLimit | null;
    retry_attempts: number;
    /** Where an alert goes when this channel could not deliver it. */
    backup_channel_id: string | null;
}

/** A channel another one may fall back to. */
export interface BackupChoice {
    id: string;
    name: string;
    kind: ChannelKind;
}

export interface Toast {
    kind: 'success' | 'info' | 'warning' | 'error';
    key: string;
    name: string;
    /** How many services an import brought in. */
    services?: number;
    detail?: string | null;
    /** How many of a selection already were as asked. */
    unchanged?: number;
    /** How many monitors of a selection alert nobody anymore. */
    silenced?: number;
    /** The monitors of a selection that were left alone, by why; `monitors` holds the first of them. */
    skipped?: SkippedMonitors[];
}

export interface SkippedMonitors {
    reason: 'scheduled' | 'timeout' | 'too_long' | 'all_channels' | 'too_many_tags';
    count: number;
    monitors: { id: string; name: string }[];
}

export interface StatusPageSummary {
    id: string;
    name: string;
    slug: string;
    published: boolean;
    monitors_count: number;
    services_count: number;
    custom_domain: string | null;
    managed_by: ManagedBy | null;
    overall: OverallStatus;
}

export interface StatusPageFormData {
    id?: string;
    name: string;
    slug: string;
    description: string | null;
    published: boolean;
    /** In the order the page lists them. */
    monitor_ids: string[];
    /** In the order the page lists them, before the monitors. */
    services: PageService[];
    custom_domain: string | null;
    logo_url: string | null;
    theme: PageTheme;
    footer_text: string | null;
    subscriptions_enabled: boolean;
    outage_mails_enabled: boolean;
}

export interface PageSubscriber {
    id: string;
    email: string;
    confirmed_at: string | null;
    created_at: string;
}

/** Something sent to the subscribers of a status page, with how that went. */
export interface PageMailing {
    id: string;
    kind: 'announcement' | 'update' | 'outage' | 'recovery';
    subject: string;
    recipients: number;
    sent: number;
    failed: number;
    waiting: number;
    created_at: string;
}

/** A service on a status page, with the roles visitors may see. A blank public name shows the internal one. */
export interface PageService {
    id: string;
    public_name: string | null;
    roles: PagePart[];
}

export interface PagePart {
    id: string;
    public_name: string | null;
}

export interface PageServiceOption {
    id: string;
    name: string;
    roles: { id: string; name: string }[];
}

/** `auto` follows each visitor's own preference. */
export type PageTheme = 'auto' | 'light' | 'dark';

/** Addresses of the SVG badges a published status page serves. */
export interface StatusBadges {
    page: string;
    monitors: { name: string; url: string }[];
}

export type AnnouncementLevel = 'info' | 'warning' | 'critical';

/** Something the team tells visitors of a status page; shown there until it is resolved. */
export interface Announcement {
    id: string;
    title: string;
    body: string | null;
    level: AnnouncementLevel;
    resolved_at: string | null;
    created_at: string;
    /** Set when it was posted on several pages at once. */
    shared_announcement_id: string | null;
}

export interface MonitorOption {
    id: string;
    name: string;
    kind: MonitorKind;
    group: string | null;
    tags: string[];
}

export type OverallStatus = 'operational' | 'partial_outage' | 'major_outage' | 'maintenance' | 'unknown';

/** One UTC day of a service. */
export interface ServiceDay {
    /** Unix seconds at which the day starts. */
    starts_at: number;
    /** Zero before the service was first measured. */
    measured_seconds: number;
    down_seconds: number;
}

/** How visitors read a service: never as at risk. */
export type PublicServiceStatus = Exclude<ServiceStatus, 'at_risk'>;

export interface PublicService {
    name: string;
    status: PublicServiceStatus;
    uptime: number | null;
    days: ServiceDay[];
    parts: { name: string; status: PublicServiceStatus }[];
}

export interface PublicStatus {
    overall: OverallStatus;
    announcements: { title: string; body: string | null; level: AnnouncementLevel; posted_at: string }[];
    /** What the team says about open incidents at the services, the newest update first. */
    reports: { name: string; status: PublicServiceStatus; updates: { body: string; posted_at: string }[] }[];
    services: PublicService[];
    monitors: {
        name: string;
        group: string | null;
        status: MonitorStatus;
        paused: boolean;
        maintenance: boolean;
        uptime: number | null;
        /** One for each day since `history_starts_at`, oldest first. */
        days: Slice[];
    }[];
    /** Unix seconds at which the first day of the history starts. */
    history_starts_at: number;
    incidents: { name: string; started_at: string; resolved_at: string | null }[];
    maintenance: PublicMaintenance[];
    generated_at: string;
}

export type ApiAccess = 'read' | 'write' | 'maintenance';

export interface ApiKey {
    id: string;
    user_id: string | null;
    name: string;
    token_prefix: string;
    access: ApiAccess;
    expires_at: string | null;
    last_used_at: string | null;
    created_at: string;
    created_by?: { name: string } | null;
    user?: { name: string } | null;
}

export type LogLevel = 'info' | 'warning' | 'error';

/** One line of the log: what happened, who did it and what it was about. */
export interface LogEntry {
    id: string;
    level: LogLevel;
    category: 'check' | 'alert' | 'change' | 'team' | 'system';
    /** A stable key such as `monitor.paused`, translated under `logs.events`. */
    event: string;
    actor_kind: 'user' | 'api_key' | 'system' | 'unknown';
    actor_id: string | null;
    actor_name: string | null;
    subject_kind: string | null;
    subject_id: string | null;
    /** The name as it was when this happened; the subject may be renamed or gone since. */
    subject_name: string | null;
    ip: string | null;
    context: Record<string, unknown>;
    created_at: string;
}
