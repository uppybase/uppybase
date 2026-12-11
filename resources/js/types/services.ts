import type { DisplayStatus } from '@/components/status-dot';
import type { MonitorKind } from '@/types';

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
    paused: boolean;
    environments: string[];
    roles: ServiceRole[];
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
}
