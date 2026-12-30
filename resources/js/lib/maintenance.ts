import { timeOptions } from '@/lib/format';
import { t } from '@/lib/i18n';
import type { DayOfWeek, LabelKind, MaintenanceSelector, Recurrence } from '@/types/maintenance';

const locale = () => (typeof document === 'undefined' ? 'en' : document.documentElement.lang || 'en');

/** The time zone the form's times are read in: the one from the profile, or else the device's. */
export function timeZoneName(): string {
    return timeOptions().timeZone ?? deviceTimeZone();
}

/** The time zone of the device the page is open on, whatever the profile says. */
export function deviceTimeZone(): string {
    return Intl.DateTimeFormat().resolvedOptions().timeZone;
}

/** What the clock on the wall reads in a time zone at an instant, as if that reading were UTC. */
function wallClock(instant: number, zone: string): number {
    const parts = new Intl.DateTimeFormat('en', {
        timeZone: zone,
        hourCycle: 'h23',
        year: 'numeric',
        month: 'numeric',
        day: 'numeric',
        hour: 'numeric',
        minute: 'numeric',
    }).formatToParts(instant);
    const part = (type: Intl.DateTimeFormatPartTypes) => Number(parts.find((found) => found.type === type)?.value);

    return Date.UTC(part('year'), part('month') - 1, part('day'), part('hour'), part('minute'));
}

/** A UTC instant as the value of a `datetime-local` input, in the time zone the reader chose. */
export function toLocalInput(timestamp: string | null): string {
    if (!timestamp) {
        return '';
    }

    const instant = new Date(timestamp).getTime();

    return Number.isNaN(instant) ? '' : new Date(wallClock(instant, timeZoneName())).toISOString().slice(0, 16);
}

/** A `datetime-local` value, read in the time zone the reader chose, as the RFC 3339 UTC instant the server expects. */
export function fromLocalInput(value: string | null): string | null {
    if (!value) {
        return null;
    }

    const wall = new Date(`${value}Z`).getTime();

    if (Number.isNaN(wall)) {
        return value;
    }

    const zone = timeZoneName();
    // The offset at the first guess is off by an hour when a clock change lies in between, so it is taken twice.
    const guess = wall - (wallClock(wall, zone) - wall);
    const instant = wall - (wallClock(guess, zone) - guess);

    return new Date(instant).toISOString().replace(/\.\d{3}Z$/, 'Z');
}

export function formatWindow(startsAt: string, endsAt: string): string {
    return new Intl.DateTimeFormat(locale(), { dateStyle: 'medium', timeStyle: 'short', ...timeOptions() }).formatRange(
        new Date(startsAt),
        new Date(endsAt),
    );
}

export function formatMoment(timestamp: string): string {
    return new Intl.DateTimeFormat(locale(), { dateStyle: 'medium', timeStyle: 'short', ...timeOptions() }).format(
        new Date(timestamp),
    );
}

export const labelKinds: LabelKind[] = ['tags', 'groups', 'environments', 'services'];

/** The labels a window follows in words, such as "Tag: acme · Environment: Production". */
export function formatSelector(selector: MaintenanceSelector): string {
    const names = new Intl.ListFormat(locale(), { type: 'disjunction' });

    return labelKinds
        .flatMap((kind) => {
            const labels = (selector[kind] ?? []).map((label) =>
                label.is_deleted ? t('maintenance.deletedLabel', { name: label.name }) : label.name,
            );

            return labels.length > 0 ? [t(`maintenance.selector.${kind}`, { names: names.format(labels) })] : [];
        })
        .join(' · ');
}

export const daysOfWeek: DayOfWeek[] = ['monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday', 'sunday'];

/** The day's name in the viewer's language; 2024-01-01 was a Monday. */
export function dayName(day: DayOfWeek, width: 'long' | 'short' = 'long'): string {
    const date = new Date(Date.UTC(2024, 0, 1 + daysOfWeek.indexOf(day)));

    return new Intl.DateTimeFormat(locale(), { weekday: width, timeZone: 'UTC' }).format(date);
}

/** A repeating window's schedule in words, such as "Every Tuesday and Thursday, 02:00–03:00 UTC". */
export function formatSchedule(recurrence: Recurrence): string {
    const time = `${recurrence.start_time}–${endTime(recurrence.start_time, recurrence.duration_minutes)}`;
    const zone = recurrence.timezone;
    let schedule: string;

    switch (recurrence.frequency) {
        case 'daily':
            schedule = t('maintenance.schedule.daily', { time, zone });
            break;
        case 'weekly': {
            const days = daysOfWeek.filter((day) => recurrence.weekdays.includes(day)).map((day) => dayName(day));
            schedule = t('maintenance.schedule.weekly', {
                days: new Intl.ListFormat(locale(), { type: 'conjunction' }).format(days),
                time,
                zone,
            });
            break;
        }
        case 'monthly':
            schedule = t('maintenance.schedule.monthly', { day: recurrence.day_of_month, time, zone });
            break;
    }

    if (!recurrence.until) {
        return schedule;
    }

    const until = new Intl.DateTimeFormat(locale(), { dateStyle: 'medium', timeZone: 'UTC' }).format(
        new Date(`${recurrence.until}T00:00:00Z`),
    );

    return t('maintenance.schedule.until', { schedule, date: until });
}

// The end is the start's wall-clock time plus the duration, wrapping past midnight...
function endTime(startTime: string, durationMinutes: number): string {
    const [hours, minutes] = startTime.split(':').map(Number);
    const end = (hours * 60 + minutes + durationMinutes) % (24 * 60);
    const pad = (value: number) => String(value).padStart(2, '0');

    return `${pad(Math.floor(end / 60))}:${pad(end % 60)}`;
}

export function timeZones(): string[] {
    const zones = typeof Intl.supportedValuesOf === 'function' ? Intl.supportedValuesOf('timeZone') : [];

    return zones.includes('UTC') ? zones : ['UTC', ...zones];
}
