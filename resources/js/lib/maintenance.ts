import { timeOptions } from '@/lib/format';
import { t } from '@/lib/i18n';
import type { DayOfWeek, Recurrence } from '@/types/maintenance';

const locale = () => (typeof document === 'undefined' ? 'en' : document.documentElement.lang || 'en');

/** A UTC instant as the value of a `datetime-local` input, in the viewer's time zone. */
export function toLocalInput(timestamp: string | null): string {
    if (!timestamp) {
        return '';
    }

    const date = new Date(timestamp);
    const pad = (value: number) => String(value).padStart(2, '0');

    return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** A `datetime-local` value, read in the viewer's time zone, as the RFC 3339 UTC instant the server expects. */
export function fromLocalInput(value: string | null): string | null {
    if (!value) {
        return null;
    }

    const date = new Date(value);

    return Number.isNaN(date.getTime()) ? value : date.toISOString().replace(/\.\d{3}Z$/, 'Z');
}

export function timeZoneName(): string {
    return Intl.DateTimeFormat().resolvedOptions().timeZone;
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
