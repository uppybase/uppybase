import type { DisplayStatus } from '@/components/status-dot';
import type { ManagedBy, MonitorKind } from '@/types';

export type ServiceStatus = 'pending' | 'up' | 'paused' | 'maintenance' | 'at_risk' | 'degraded' | 'down';

export type RoleKind =
    | 'front_door'
    | 'load_balancer'
    | 'frontend'
    | 'app_server'
    | 'api'
    | 'database'
    | 'cache'
    | 'queue'
    | 'workers'
    | 'storage'
    | 'other';

export type Impact = 'critical' | 'supporting';

export type Requirement = 'redundant' | 'quorum' | 'custom' | 'all';

export interface RoleMember {
    id: string;
    name: string;
    kind: MonitorKind;
    target: string | null;
    status: DisplayStatus;
    /** Since when the monitor has been up, down or pending. */
    status_changed_at: string | null;
    primary: boolean;
}

export interface ServiceRole {
    id: string;
    kind: RoleKind;
    name: string;
    impact: Impact;
    requirement: Requirement;
    min_up: number | null;
    external: boolean;
    status: ServiceStatus;
    working: number;
    total: number;
    minimum: number;
    monitors: RoleMember[];
}

export interface ServiceSummary {
    id: string;
    name: string;
    group: string | null;
    status: ServiceStatus;
    /** What its own roles say, before the services it depends on are counted in. */
    own_status: ServiceStatus;
    /** The service at the start of the chain that makes this one read worse than its own roles do. */
    cause: { id: string; name: string } | null;
    depends_on: ServiceNeighbour[];
    used_by: ServiceNeighbour[];
    /** The share of the last 30 days that it was not down, from 0 to 1. */
    uptime: number | null;
    /** Since when its uptime is measured. */
    measured_since: string;
    paused: boolean;
    /** What someone reported about it, for as long as that incident is open. */
    reported_status: 'degraded' | 'down' | null;
    /** Since when nothing is sent about the service itself; null when it is not muted. */
    muted_at: string | null;
    environments: string[];
    managed_by: ManagedBy | null;
    roles: ServiceRole[];
}

/** Another service at one end of a dependency, with what its outage means for the service that depends. */
export interface ServiceNeighbour {
    id: string;
    name: string;
    impact: Impact;
    status: ServiceStatus;
}

/** Another service this one could depend on. */
export interface ServiceOption {
    id: string;
    name: string;
    /** It already needs this service, so depending on it would make a circle. */
    needs_this: boolean;
}

/** What the form fills in when a role's kind is picked. */
export interface KindOption {
    kind: RoleKind;
    label: string;
    impact: Impact;
    requirement: Requirement;
    requirement_for_many: Requirement;
}

export interface ServiceMonitorOption {
    id: string;
    name: string;
    kind: MonitorKind;
    target: string | null;
    group: string | null;
    environment: string | null;
    /** The other service this monitor already sits in, which rules it out here. */
    service: string | null;
}

export interface RoleData {
    id: string | null;
    kind: RoleKind;
    name: string;
    impact: Impact;
    requirement: Requirement;
    min_up: number | null;
    external: boolean;
    monitors: { id: string; primary: boolean }[];
}

export interface ServiceData {
    id?: string;
    name: string;
    group: string | null;
    roles: RoleData[];
    depends_on: { id: string; impact: Impact }[];
}
