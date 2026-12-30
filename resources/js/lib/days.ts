import { dayKey, formatDay } from '@/lib/format';
import { t } from '@/lib/i18n';

/** Entries under the day they happened on, in the reader's own time zone. */
export function byDay<T extends { created_at: string }>(entries: T[]): [string, T[]][] {
    const days = new Map<string, T[]>();

    for (const entry of entries) {
        const key = dayKey(entry.created_at);
        days.set(key, [...(days.get(key) ?? []), entry]);
    }

    return [...days];
}

export function dayLabel(timestamp: string): string {
    const day = 24 * 60 * 60 * 1000;
    const now = new Date();

    if (dayKey(timestamp) === dayKey(now.toISOString())) {
        return t('logs.days.today');
    }

    if (dayKey(timestamp) === dayKey(new Date(now.getTime() - day).toISOString())) {
        return t('logs.days.yesterday');
    }

    return formatDay(timestamp, now);
}
