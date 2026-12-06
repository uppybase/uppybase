import type { PublicMaintenance } from '@/types/maintenance';

export type Role = 'admin' | 'viewer';

export interface AuthUser {
    id: string;
    name: string;
    email: string;
    role: Role;
    /** Only on the Team page; whether two-factor authentication is on. */
    two_factor_confirmed_at?: string | null;
}

export interface Invitation {
    id: string;
    email: string;
    role: Role;
    expires_at: string;
}

export interface SharedProps {
    name: string;
    auth: { user: AuthUser | null };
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

export interface MonitorSummary {
    id: string;
    name: string;
    kind: MonitorKind;
    target: string | null;
    status: MonitorStatus;
    paused: boolean;
    maintenance: boolean;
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
    /** What a failed HTTP check got back: the status line and the start of the body. */
    response: string | null;
    checked_at: string;
}

export type ChannelKind = 'email' | 'slack' | 'discord' | 'telegram' | 'teams' | 'ntfy' | 'pagerduty' | 'webhook';

export interface Channel {
    id: string;
    name: string;
    kind: ChannelKind;
    enabled: boolean;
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
}

export interface Toast {
    kind: 'success' | 'info' | 'warning' | 'error';
    key: string;
    name: string;
    detail?: string | null;
}

export interface StatusPageSummary {
    id: string;
    name: string;
    slug: string;
    published: boolean;
    monitors_count: number;
    custom_domain: string | null;
}

export interface StatusPageFormData {
    id?: string;
    name: string;
    slug: string;
    description: string | null;
    published: boolean;
    /** In the order the page lists them. */
    monitor_ids: string[];
    custom_domain: string | null;
    logo_url: string | null;
    theme: PageTheme;
    footer_text: string | null;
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
}

export interface MonitorOption {
    id: string;
    name: string;
    kind: MonitorKind;
    group: string | null;
}

export type OverallStatus = 'operational' | 'partial_outage' | 'major_outage' | 'maintenance' | 'unknown';

export interface PublicStatus {
    overall: OverallStatus;
    announcements: { title: string; body: string | null; level: AnnouncementLevel; posted_at: string }[];
    monitors: {
        name: string;
        group: string | null;
        status: MonitorStatus;
        paused: boolean;
        maintenance: boolean;
        uptime: number | null;
        buckets: Bucket[];
    }[];
    incidents: { monitor: string; started_at: string; resolved_at: string | null }[];
    maintenance: PublicMaintenance[];
    generated_at: string;
}

export type ApiAccess = 'read' | 'write';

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
