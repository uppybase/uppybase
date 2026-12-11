import { CalendarDays } from 'lucide-react';
import { useState } from 'react';

import { Button } from '@/components/ui/button';
import { Calendar } from '@/components/ui/calendar';
import { Label } from '@/components/ui/label';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { timeOptions } from '@/lib/format';
import { t } from '@/lib/i18n';
import { toLocalInput } from '@/lib/maintenance';
import { cn } from '@/lib/utils';

const locale = () => (typeof document === 'undefined' ? 'en' : document.documentElement.lang || 'en');
const pad = (value: number) => String(value).padStart(2, '0');

const selectClass =
    'h-9 rounded-md border border-input bg-transparent px-2 font-mono text-sm shadow-xs outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 dark:bg-input/30';

interface Props {
    name: string;
    label: string;
    hint?: string;
    error?: string;
    /** What the clock on the wall reads: `2026-12-20T09:00`, or `2026-12-20` for a date alone. Empty for none. */
    value: string;
    onChange: (value: string) => void;
    /** A date alone, without a time of day. */
    dateOnly?: boolean;
    /** The earliest day to offer, in the same form as the value. */
    min?: string;
    /** Whether the field may be left empty; it then offers to clear it. */
    optional?: boolean;
    className?: string;
}

/** The value read as if it were UTC, so that formatting it in UTC gives back what the wall clock says. */
function asUtc(value: string): Date {
    return new Date(value.length === 10 ? `${value}T00:00Z` : `${value}Z`);
}

/** The day of a value as the calendar wants it: midnight on the device, whatever zone the value is in. */
function toDay(value: string): Date {
    const [year, month, day] = value.slice(0, 10).split('-').map(Number);

    return new Date(year, month - 1, day);
}

function hourLabel(hour: number): string {
    const { hourCycle } = timeOptions();

    return new Intl.DateTimeFormat(locale(), {
        hour: hourCycle === 'h23' ? '2-digit' : 'numeric',
        hourCycle,
        timeZone: 'UTC',
    })
        .format(Date.UTC(2024, 0, 1, hour))
        .replace(/^24/, '00');
}

/**
 * A day from a calendar and, unless it is a date alone, a time of day beside it. It reads and shows the time zone
 * and clock from the profile, which the browser's own date field does not.
 */
export function DateTimeField({
    name,
    label,
    hint,
    error,
    value,
    onChange,
    dateOnly,
    min,
    optional,
    className,
}: Props) {
    const [open, setOpen] = useState(false);
    const describedBy = error ? `${name}-error` : hint ? `${name}-hint` : undefined;
    // "Now" in the profile's time zone: today for the calendar, and the coming hour as the time to start from.
    const now = toLocalInput(new Date().toISOString());
    const date = value.slice(0, 10);
    // Without a time yet: an hour after the earliest moment allowed, such as the start of the window, or else the
    // coming hour.
    const from = min && min.length > 10 ? min : now;
    const [hour, minute] =
        value.length > 10
            ? value.slice(11).split(':').map(Number)
            : [(Number(from.slice(11, 13)) + 1) % 24, from === now ? 0 : Number(from.slice(14, 16))];
    const minutes = [...new Set([...Array.from({ length: 12 }, (_, index) => index * 5), minute])].sort(
        (a, b) => a - b,
    );

    const change = (nextDate: string, nextHour: number, nextMinute: number) =>
        onChange(dateOnly ? nextDate : `${nextDate}T${pad(nextHour)}:${pad(nextMinute)}`);

    const shown = value
        ? new Intl.DateTimeFormat(locale(), {
              dateStyle: 'medium',
              ...(dateOnly ? {} : { timeStyle: 'short', hourCycle: timeOptions().hourCycle }),
              timeZone: 'UTC',
          }).format(asUtc(value))
        : t(dateOnly ? 'dateTime.pickDate' : 'dateTime.pickDateTime');

    return (
        <div className={cn('grid content-start gap-2', className)}>
            <Label htmlFor={name}>{label}</Label>
            <Popover open={open} onOpenChange={setOpen}>
                <PopoverTrigger asChild>
                    <button
                        id={name}
                        type="button"
                        aria-invalid={Boolean(error)}
                        aria-describedby={describedBy}
                        className={cn(
                            'flex h-9 w-full items-center gap-2 rounded-md border border-input bg-transparent px-3 text-left text-base shadow-xs transition-[color,box-shadow] outline-none md:text-sm dark:bg-input/30',
                            'focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50',
                            'aria-invalid:border-destructive aria-invalid:ring-destructive/20',
                            !value && 'text-muted-foreground',
                        )}
                    >
                        <CalendarDays className="size-4 shrink-0 text-muted-foreground" />
                        <span className="truncate">{shown}</span>
                    </button>
                </PopoverTrigger>
                <PopoverContent align="start" className="w-auto">
                    <Calendar
                        mode="single"
                        required
                        selected={date ? toDay(date) : undefined}
                        defaultMonth={toDay(date || min || now)}
                        today={toDay(now)}
                        disabled={min ? { before: toDay(min) } : undefined}
                        onSelect={(day) => {
                            change(
                                `${day.getFullYear()}-${pad(day.getMonth() + 1)}-${pad(day.getDate())}`,
                                hour,
                                minute,
                            );

                            if (dateOnly) {
                                setOpen(false);
                            }
                        }}
                    />
                    <div className="mt-3 flex items-center gap-2 border-t pt-3">
                        {!dateOnly && (
                            <>
                                <select
                                    aria-label={t('dateTime.hour')}
                                    className={selectClass}
                                    value={hour}
                                    disabled={!date}
                                    onChange={(event) => change(date, Number(event.target.value), minute)}
                                >
                                    {Array.from({ length: 24 }, (_, option) => (
                                        <option key={option} value={option}>
                                            {hourLabel(option)}
                                        </option>
                                    ))}
                                </select>
                                <span className="text-muted-foreground">:</span>
                                <select
                                    aria-label={t('dateTime.minute')}
                                    className={selectClass}
                                    value={minute}
                                    disabled={!date}
                                    onChange={(event) => change(date, hour, Number(event.target.value))}
                                >
                                    {minutes.map((option) => (
                                        <option key={option} value={option}>
                                            {pad(option)}
                                        </option>
                                    ))}
                                </select>
                            </>
                        )}
                        <span className="ml-auto flex gap-2">
                            {optional && value && (
                                <Button
                                    type="button"
                                    size="sm"
                                    variant="ghost"
                                    onClick={() => {
                                        onChange('');
                                        setOpen(false);
                                    }}
                                >
                                    {t('dateTime.clear')}
                                </Button>
                            )}
                            {!dateOnly && (
                                <Button type="button" size="sm" onClick={() => setOpen(false)}>
                                    {t('dateTime.done')}
                                </Button>
                            )}
                        </span>
                    </div>
                </PopoverContent>
            </Popover>
            {error ? (
                <p id={`${name}-error`} className="text-sm text-destructive">
                    {error}
                </p>
            ) : (
                hint && (
                    <p id={`${name}-hint`} className="text-sm text-muted-foreground">
                        {hint}
                    </p>
                )
            )}
        </div>
    );
}
