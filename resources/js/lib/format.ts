const locale = () => (typeof document === 'undefined' ? 'en' : document.documentElement.lang || 'en');

export type Clock = 'auto' | '12h' | '24h';

export interface TimePreferences {
    /** An IANA time zone; without one the device decides. */
    timezone?: string | null;
    clock?: Clock | null;
}

let preferences: Intl.DateTimeFormatOptions = {};

/** What a person chose for times, as the options every time on screen is formatted with. */
export function timeOptionsFor(chosen: TimePreferences | null | undefined): Intl.DateTimeFormatOptions {
    const options: Intl.DateTimeFormatOptions = {};

    if (chosen?.timezone && isTimeZone(chosen.timezone)) {
        options.timeZone = chosen.timezone;
    }

    if (chosen?.clock === '12h' || chosen?.clock === '24h') {
        options.hourCycle = chosen.clock === '12h' ? 'h12' : 'h23';
    }

    return options;
}

/** Makes every time formatted from here on follow the signed-in person's choices; `null` goes back to the device. */
export function setTimePreferences(chosen: TimePreferences | null | undefined) {
    preferences = timeOptionsFor(chosen);
}

/** The reader's time zone and clock, for formatting a moment the way the rest of the app does. */
export function timeOptions(): Intl.DateTimeFormatOptions {
    return preferences;
}

export function isTimeZone(zone: string): boolean {
    try {
        new Intl.DateTimeFormat('en', { timeZone: zone });

        return true;
    } catch {
        return false;
    }
}

/** The calendar day a moment falls on for the reader, as year-month-day. */
function calendarDay(date: Date): string {
    return new Intl.DateTimeFormat('en-CA', {
        year: 'numeric',
        month: '2-digit',
        day: '2-digit',
        timeZone: preferences.timeZone,
    }).format(date);
}

export function formatUptime(uptime: number | null): string {
    if (uptime === null) {
        return '–';
    }

    return new Intl.NumberFormat(locale(), {
        style: 'percent',
        maximumFractionDigits: 2,
        // Rounding 99.996% up to 100% would hide a failure.
        roundingMode: 'floor',
    }).format(uptime);
}

export function formatDuration(milliseconds: number | null): string {
    if (milliseconds === null) {
        return '–';
    }

    if (milliseconds >= 60_000) {
        const seconds = Math.round(milliseconds / 1000);

        return seconds < 3600 ? `${Math.floor(seconds / 60)}m ${seconds % 60}s` : formatSeconds(seconds);
    }

    return milliseconds < 1000
        ? `${milliseconds} ms`
        : `${new Intl.NumberFormat(locale(), { maximumFractionDigits: 2 }).format(milliseconds / 1000)} s`;
}

export function formatRelative(timestamp: string, now = Date.now()): string {
    const seconds = Math.round((new Date(timestamp).getTime() - now) / 1000);
    const format = new Intl.RelativeTimeFormat(locale(), { numeric: 'auto', style: 'narrow' });

    if (Math.abs(seconds) < 60) {
        return format.format(seconds, 'second');
    }

    if (Math.abs(seconds) < 3600) {
        return format.format(Math.round(seconds / 60), 'minute');
    }

    if (Math.abs(seconds) < 86400) {
        return format.format(Math.round(seconds / 3600), 'hour');
    }

    return format.format(Math.round(seconds / 86400), 'day');
}

export function formatTimeRange(startSeconds: number, lengthSeconds: number): string {
    if (lengthSeconds >= 86400) {
        // Day buckets are cut at midnight UTC, so they are labelled with their UTC date.
        return new Intl.DateTimeFormat(locale(), {
            month: 'short',
            day: 'numeric',
            year: 'numeric',
            timeZone: 'UTC',
        }).format(new Date(startSeconds * 1000));
    }

    // Buckets longer than an hour span days on the longer periods, so they need a date too.
    const format = new Intl.DateTimeFormat(locale(), {
        ...(lengthSeconds > 3600 ? { month: 'short', day: 'numeric' } : {}),
        hour: '2-digit',
        minute: '2-digit',
        ...preferences,
    });

    return format.formatRange(new Date(startSeconds * 1000), new Date((startSeconds + lengthSeconds) * 1000));
}

/** A stretch of time between two moments; past an hour it names the days as well, since it may cross midnight. */
export function formatPeriod(startSeconds: number, endSeconds: number): string {
    const format = new Intl.DateTimeFormat(locale(), {
        ...(endSeconds - startSeconds > 3600 ? { month: 'short', day: 'numeric' } : {}),
        hour: '2-digit',
        minute: '2-digit',
        ...preferences,
    });

    return format.formatRange(new Date(startSeconds * 1000), new Date(endSeconds * 1000));
}

export function formatAxisTime(seconds: number, lengthSeconds: number): string {
    const options: Intl.DateTimeFormatOptions =
        lengthSeconds > 3600 ? { month: 'short', day: 'numeric' } : { hour: '2-digit', minute: '2-digit' };

    return new Intl.DateTimeFormat(locale(), { ...options, ...preferences }).format(new Date(seconds * 1000));
}

export function formatDateTime(timestamp: string): string {
    return new Intl.DateTimeFormat(locale(), {
        month: 'short',
        day: 'numeric',
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
        ...preferences,
    }).format(new Date(timestamp));
}

/** A moment in full, for a tooltip: the weekday, the date with its year, the second and the time zone. */
export function formatExact(timestamp: string): string {
    return new Intl.DateTimeFormat(locale(), {
        weekday: 'short',
        year: 'numeric',
        month: 'short',
        day: 'numeric',
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
        timeZoneName: 'short',
        ...preferences,
    }).format(new Date(timestamp));
}

/** A moment to the minute, for readers who have no use for the second a check ran in. */
export function formatDateMinute(timestamp: string): string {
    return new Intl.DateTimeFormat(locale(), {
        month: 'short',
        day: 'numeric',
        hour: '2-digit',
        minute: '2-digit',
        ...preferences,
    }).format(new Date(timestamp));
}

/** The time of day, for rows that sit under a heading with their date. */
export function formatClock(timestamp: string): string {
    return new Intl.DateTimeFormat(locale(), {
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
        ...preferences,
    }).format(new Date(timestamp));
}

/** A key that is the same for every moment of one day in the reader's time zone. */
export function dayKey(timestamp: string): string {
    return calendarDay(new Date(timestamp));
}

/** The date as a heading: the weekday and day, with the year only when it is not this one. */
export function formatDay(timestamp: string, now = new Date()): string {
    const date = new Date(timestamp);

    return new Intl.DateTimeFormat(locale(), {
        weekday: 'long',
        month: 'long',
        day: 'numeric',
        year: calendarDay(date).slice(0, 4) === calendarDay(now).slice(0, 4) ? undefined : 'numeric',
        timeZone: preferences.timeZone,
    }).format(date);
}

export function formatCount(count: number): string {
    return new Intl.NumberFormat(locale()).format(count);
}

/** A length of time set in seconds, in the largest unit that keeps it whole: 90 seconds, 5 minutes, 2 hours, 7 days. */
export function formatInterval(seconds: number): string {
    const [value, unit] =
        seconds % 86_400 === 0
            ? [seconds / 86_400, 'day']
            : seconds % 3600 === 0
              ? [seconds / 3600, 'hour']
              : seconds % 60 === 0
                ? [seconds / 60, 'minute']
                : [seconds, 'second'];

    return new Intl.NumberFormat(locale(), { style: 'unit', unit, unitDisplay: 'long' }).format(value);
}

export function formatSpan(fromTimestamp: string, toTimestamp: string): string {
    return formatSeconds(
        Math.max(0, Math.round((new Date(toTimestamp).getTime() - new Date(fromTimestamp).getTime()) / 1000)),
    );
}

/** A length of time in whole seconds, such as 45s, 12m or 1h 59m. */
export function formatSeconds(seconds: number): string {
    if (seconds < 60) {
        return `${seconds}s`;
    }

    if (seconds < 3600) {
        return `${Math.round(seconds / 60)}m`;
    }

    // Rounding the minutes down keeps 1h 59m 40s from reading as 1h 60m.
    return `${Math.floor(seconds / 3600)}h ${Math.floor((seconds % 3600) / 60)}m`;
}

export function formatBytes(bytes: number): string {
    const units = ['byte', 'kilobyte', 'megabyte', 'gigabyte', 'terabyte'];
    const exponent = Math.min(Math.floor(Math.log(Math.max(bytes, 1)) / Math.log(1024)), units.length - 1);

    return new Intl.NumberFormat(locale(), {
        style: 'unit',
        unit: units[exponent],
        unitDisplay: 'short',
        maximumFractionDigits: exponent === 0 ? 0 : 1,
    }).format(bytes / 1024 ** exponent);
}
