import { useEffect, useState } from 'react';

import { Field } from '@/components/field';
import { TimeZoneField } from '@/components/time-zone-field';
import { t } from '@/lib/i18n';

interface Props {
    expression: string;
    timezone: string;
    errors: { expression?: string; timezone?: string };
    onChange: (change: { expression?: string; timezone?: string }) => void;
}

interface Preview {
    /** What this is the preview of, so one that is no longer true is not shown. */
    of: string;
    upcoming: string[];
    problem: string | null;
}

/** A cron expression with its time zone, and the next moments it comes down to. */
export function CronFields({ expression, timezone, errors, onChange }: Props) {
    const preview = usePreview(expression, timezone);

    return (
        <div className="grid gap-4">
            <div className="grid gap-4 sm:grid-cols-2">
                <Field
                    name="cron_expression"
                    label={t('monitors.form.cron')}
                    hint={t('monitors.form.cronHint')}
                    error={errors.expression}
                    value={expression}
                    placeholder="0 3 * * *"
                    autoComplete="off"
                    spellCheck={false}
                    className="font-mono"
                    onChange={(event) => onChange({ expression: event.target.value })}
                />
                <TimeZoneField
                    name="cron_timezone"
                    label={t('monitors.form.cronTimezone')}
                    hint={t('monitors.form.cronTimezoneHint')}
                    error={errors.timezone}
                    value={timezone}
                    onChange={(zone) => onChange({ timezone: zone })}
                />
            </div>
            {preview && (preview.problem === null || preview.problem !== errors.expression) && (
                <div aria-live="polite" className="rounded-lg border bg-background px-3 py-2.5 text-sm">
                    {preview.problem ? (
                        <p className="text-status-degraded">{preview.problem}</p>
                    ) : (
                        <>
                            <p className="text-muted-foreground">
                                {t('monitors.form.cronUpcoming', { zone: timezone })}
                            </p>
                            <ul className="mt-1 grid gap-0.5 font-mono text-[13px]">
                                {preview.upcoming.map((moment) => (
                                    <li key={moment}>{formatIn(moment, timezone)}</li>
                                ))}
                            </ul>
                        </>
                    )}
                </div>
            )}
        </div>
    );
}

/** The moment on the clock the job runs by, whatever zone the reader has set. */
function formatIn(moment: string, timeZone: string): string {
    return new Intl.DateTimeFormat(document.documentElement.lang || 'en', {
        weekday: 'short',
        day: 'numeric',
        month: 'short',
        hour: '2-digit',
        minute: '2-digit',
        hourCycle: 'h23',
        timeZoneName: 'short',
        timeZone,
    }).format(new Date(moment));
}

function usePreview(expression: string, timezone: string): Preview | null {
    const [preview, setPreview] = useState<Preview | null>(null);
    const query = new URLSearchParams({ expression: expression.trim(), timezone }).toString();
    const isFilled = expression.trim() !== '' && timezone !== '';

    useEffect(() => {
        if (!isFilled) {
            return;
        }

        const request = new AbortController();
        const timer = setTimeout(() => {
            fetch(`/heartbeat-schedules/preview?${query}`, {
                headers: { Accept: 'application/json' },
                signal: request.signal,
            })
                .then((response) => (response.ok ? response.json() : Promise.reject(new Error(response.statusText))))
                .then((answer: Omit<Preview, 'of'>) => setPreview({ ...answer, of: query }))
                // Without an answer there is nothing to show; saving still says what is wrong.
                .catch(() => {});
        }, 300);

        return () => {
            clearTimeout(timer);
            request.abort();
        };
    }, [query, isFilled]);

    return isFilled && preview?.of === query ? preview : null;
}
