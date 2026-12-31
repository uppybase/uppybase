import type { TagColor } from '@/types/tags';

export type MaintenanceState = 'active' | 'upcoming' | 'past';

export type Frequency = 'daily' | 'weekly' | 'monthly';

export type DayOfWeek = 'monday' | 'tuesday' | 'wednesday' | 'thursday' | 'friday' | 'saturday' | 'sunday';

interface RecurrenceTiming {
    /** Local wall-clock time in `timezone`, as `HH:MM`. */
    start_time: string;
    duration_minutes: number;
    timezone: string;
    /** The last local date an occurrence may start on. */
    until: string | null;
}

export type Recurrence =
    | (RecurrenceTiming & { frequency: 'daily' })
    | (RecurrenceTiming & { frequency: 'weekly'; weekdays: DayOfWeek[] })
    | (RecurrenceTiming & { frequency: 'monthly'; day_of_month: number });

export interface Occurrence {
    starts_at: string;
    ends_at: string;
}

export type LabelKind = 'tags' | 'groups' | 'environments' | 'services';

/** Labels a window follows. One that was deleted stays and matches nothing; null means the kind does not matter. */
export type MaintenanceSelector = Record<LabelKind, { id: string; name: string; is_deleted: boolean }[] | null>;

/** What can be chosen from: tags, groups and environments by their name, services by their id. */
export type LabelOptions = Record<LabelKind, { id: string; name: string; color?: TagColor }[]>;

export type SelectorChoices = Record<LabelKind, string[]>;

export type Covers = 'all' | 'chosen' | 'labels';

export interface MaintenanceWindowSummary {
    id: string;
    title: string;
    description: string | null;
    /** The window, or a repeating window's first occurrence. */
    starts_at: string;
    ends_at: string;
    recurrence: Recurrence | null;
    /** The occurrence in progress, or else the next one; null once the window is over. */
    next: Occurrence | null;
    all_monitors: boolean;
    /** The monitors chosen one by one. They are only named while there are few of them. */
    chosen: { monitors: number; groups: number; names: string[] };
    selector: MaintenanceSelector | null;
    /** How many monitors it covers now; null for all of them, and once the window is over. */
    covered: number | null;
    state: MaintenanceState;
}

/** A window as the server sends it to the form. */
export interface MaintenanceWindowData {
    id?: string;
    title: string;
    description: string | null;
    starts_at: string | null;
    ends_at: string | null;
    recurrence: Recurrence | null;
    all_monitors: boolean;
    monitor_ids: string[];
    selector: MaintenanceSelector | null;
}

export type Repeat = 'once' | Frequency;

/** Times are local `datetime-local` values while the form is being edited; number fields hold their input text. */
export interface MaintenanceWindowFormData {
    title: string;
    description: string;
    repeat: Repeat;
    starts_at: string;
    ends_at: string;
    weekdays: DayOfWeek[];
    day_of_month: string;
    start_time: string;
    duration_minutes: string;
    timezone: string;
    until: string;
    covers: Covers;
    monitor_ids: string[];
    choices: SelectorChoices;
}

/** An active or upcoming window that covers the monitor being viewed, with its current or next occurrence. */
export interface MonitorMaintenance {
    id: string;
    title: string;
    starts_at: string;
    ends_at: string;
    recurrence: Recurrence | null;
    active: boolean;
}

/** What visitors of a status page learn about planned work: no ids, and only the page's own monitors. */
export interface PublicMaintenance {
    /** Null when the work is only inside a service, as it may name what the page hides. */
    title: string | null;
    description: string | null;
    starts_at: string;
    ends_at: string;
    recurrence: Recurrence | null;
    active: boolean;
    /** The monitors and services it touches. */
    affects: string[];
}
