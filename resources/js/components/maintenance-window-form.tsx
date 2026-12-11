import { DateTimeField } from '@/components/date-time-field';
import { timeOptions } from '@/lib/format';
import { Link, useForm } from '@inertiajs/react';
import type { FormEvent } from 'react';

import { Field } from '@/components/field';
import { TimeZoneField } from '@/components/time-zone-field';
import { MonitorChecklist } from '@/components/monitor-checklist';
import { Section } from '@/components/section';
import { Segmented } from '@/components/segmented';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Label } from '@/components/ui/label';
import { keepErrorsInView } from '@/lib/form';
import { t } from '@/lib/i18n';
import { dayName, daysOfWeek, formatSchedule, fromLocalInput, timeZoneName, toLocalInput } from '@/lib/maintenance';
import { cn } from '@/lib/utils';
import type { MonitorOption } from '@/types';
import type {
    DayOfWeek,
    MaintenanceWindowData,
    MaintenanceWindowFormData,
    Recurrence,
    Repeat,
} from '@/types/maintenance';

interface Props {
    window: MaintenanceWindowData;
    monitors: MonitorOption[];
    submitLabel: string;
}

export function MaintenanceWindowForm({ window, monitors, submitLabel }: Props) {
    const form = useForm<MaintenanceWindowFormData>(initialData(window));
    const { data } = form;
    const errors = form.errors as Record<string, string | undefined>;
    const recurrence = toRecurrence(data);

    form.transform(({ repeat, ...values }) => ({
        title: values.title,
        description: values.description,
        starts_at: repeat === 'once' ? fromLocalInput(values.starts_at) : null,
        ends_at: repeat === 'once' ? fromLocalInput(values.ends_at) : null,
        recurrence:
            repeat === 'once'
                ? null
                : {
                      frequency: repeat,
                      weekdays: repeat === 'weekly' ? values.weekdays : [],
                      day_of_month: repeat === 'monthly' ? toNumber(values.day_of_month) : null,
                      start_time: values.start_time,
                      duration_minutes: toNumber(values.duration_minutes),
                      timezone: values.timezone,
                      until: values.until || null,
                  },
        all_monitors: values.all_monitors,
        monitor_ids: values.monitor_ids,
    }));

    const repeats: { value: Repeat; label: string }[] = [
        { value: 'once', label: t('maintenance.form.repeat.once') },
        { value: 'daily', label: t('maintenance.form.repeat.daily') },
        { value: 'weekly', label: t('maintenance.form.repeat.weekly') },
        { value: 'monthly', label: t('maintenance.form.repeat.monthly') },
    ];

    function submit(event: FormEvent) {
        event.preventDefault();

        if (window.id) {
            form.put(`/maintenance/${window.id}`, keepErrorsInView);
        } else {
            form.post('/maintenance', keepErrorsInView);
        }
    }

    function toggleDay(day: DayOfWeek) {
        form.setData(
            'weekdays',
            data.weekdays.includes(day)
                ? data.weekdays.filter((existing) => existing !== day)
                : [...data.weekdays, day],
        );
    }

    return (
        <form onSubmit={submit} className="grid gap-6">
            <Section title={t('maintenance.form.details')}>
                <Field
                    name="title"
                    label={t('maintenance.form.title')}
                    placeholder={t('maintenance.form.titlePlaceholder')}
                    value={data.title}
                    error={errors.title}
                    onChange={(event) => form.setData('title', event.target.value)}
                />
                <Field
                    name="description"
                    label={t('maintenance.form.description')}
                    hint={t('maintenance.form.descriptionHint')}
                    value={data.description}
                    error={errors.description}
                    onChange={(event) => form.setData('description', event.target.value)}
                />
            </Section>

            <Section
                title={t('maintenance.form.schedule')}
                description={
                    data.repeat === 'once'
                        ? t('maintenance.form.scheduleHint', { zone: timeZoneName() })
                        : t('maintenance.form.recurringHint')
                }
            >
                <div>
                    <Segmented<Repeat>
                        label={t('maintenance.form.repeat.label')}
                        value={data.repeat}
                        options={repeats}
                        onChange={(repeat) => form.setData('repeat', repeat)}
                    />
                </div>

                {data.repeat === 'once' ? (
                    <div className="grid gap-4 sm:grid-cols-2">
                        <DateTimeField
                            name="starts_at"
                            label={t('maintenance.form.startsAt')}
                            value={data.starts_at}
                            error={errors.starts_at}
                            onChange={(value) => form.setData('starts_at', value)}
                        />
                        <DateTimeField
                            name="ends_at"
                            label={t('maintenance.form.endsAt')}
                            value={data.ends_at}
                            min={data.starts_at || undefined}
                            error={errors.ends_at}
                            onChange={(value) => form.setData('ends_at', value)}
                        />
                    </div>
                ) : (
                    <>
                        {data.repeat === 'weekly' && (
                            <div className="grid gap-2">
                                <Label id="weekdays-label">{t('maintenance.form.weekdays')}</Label>
                                <div role="group" aria-labelledby="weekdays-label" className="flex flex-wrap gap-1">
                                    {daysOfWeek.map((day) => (
                                        <button
                                            key={day}
                                            type="button"
                                            aria-pressed={data.weekdays.includes(day)}
                                            aria-label={dayName(day)}
                                            onClick={() => toggleDay(day)}
                                            className={cn(
                                                'min-w-12 rounded-md border px-3 py-1.5 font-mono text-xs font-medium text-muted-foreground transition-colors outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50',
                                                data.weekdays.includes(day) &&
                                                    'border-brand bg-brand-soft text-brand hover:text-brand',
                                            )}
                                        >
                                            {dayName(day, 'short')}
                                        </button>
                                    ))}
                                </div>
                                {errors['recurrence.weekdays'] && (
                                    <p className="text-sm text-destructive">{errors['recurrence.weekdays']}</p>
                                )}
                            </div>
                        )}

                        {data.repeat === 'monthly' && (
                            <Field
                                type="number"
                                name="day_of_month"
                                label={t('maintenance.form.dayOfMonth')}
                                hint={t('maintenance.form.dayOfMonthHint')}
                                min={1}
                                max={31}
                                className="max-w-28"
                                value={data.day_of_month}
                                error={errors['recurrence.day_of_month']}
                                onChange={(event) => form.setData('day_of_month', event.target.value)}
                            />
                        )}

                        <div className="grid gap-4 sm:grid-cols-3">
                            <Field
                                type="time"
                                name="start_time"
                                label={t('maintenance.form.startTime')}
                                value={data.start_time}
                                error={errors['recurrence.start_time']}
                                onChange={(event) => form.setData('start_time', event.target.value)}
                            />
                            <Field
                                type="number"
                                name="duration_minutes"
                                label={t('maintenance.form.duration')}
                                hint={t('maintenance.form.durationHint')}
                                min={1}
                                max={1440}
                                value={data.duration_minutes}
                                error={errors['recurrence.duration_minutes']}
                                onChange={(event) => form.setData('duration_minutes', event.target.value)}
                            />
                            <TimeZoneField
                                name="timezone"
                                label={t('maintenance.form.timezone')}
                                value={data.timezone}
                                error={errors['recurrence.timezone']}
                                onChange={(zone) => form.setData('timezone', zone)}
                            />
                        </div>

                        <DateTimeField
                            dateOnly
                            optional
                            name="until"
                            label={t('maintenance.form.until')}
                            hint={t('maintenance.form.untilHint')}
                            className="max-w-64"
                            value={data.until}
                            error={errors['recurrence.until']}
                            onChange={(value) => form.setData('until', value)}
                        />

                        {recurrence && (
                            <p className="font-mono text-xs text-muted-foreground">{formatSchedule(recurrence)}</p>
                        )}
                    </>
                )}
            </Section>

            <Section title={t('maintenance.form.monitors')} description={t('maintenance.form.monitorsHint')}>
                <div className="flex items-start gap-2">
                    <Checkbox
                        id="all_monitors"
                        checked={data.all_monitors}
                        onCheckedChange={(checked) => form.setData('all_monitors', checked === true)}
                        className="mt-0.5"
                    />
                    <div className="grid gap-1">
                        <Label htmlFor="all_monitors">{t('maintenance.form.allMonitors')}</Label>
                        <p className="text-sm text-muted-foreground">{t('maintenance.form.allMonitorsHint')}</p>
                    </div>
                </div>

                {!data.all_monitors &&
                    (monitors.length === 0 ? (
                        <p className="text-sm text-muted-foreground">{t('maintenance.form.noMonitors')}</p>
                    ) : (
                        <MonitorChecklist
                            monitors={monitors}
                            selected={data.monitor_ids}
                            onChange={(ids) => form.setData('monitor_ids', ids)}
                        />
                    ))}
                {errors.monitor_ids && <p className="text-sm text-destructive">{errors.monitor_ids}</p>}
            </Section>

            <div className="flex items-center justify-end gap-2">
                <Button variant="ghost" asChild>
                    <Link href="/maintenance">{t('maintenance.cancel')}</Link>
                </Button>
                <Button type="submit" disabled={form.processing}>
                    {submitLabel}
                </Button>
            </div>
        </form>
    );
}

function initialData(window: MaintenanceWindowData): MaintenanceWindowFormData {
    const recurrence = window.recurrence;

    return {
        title: window.title,
        description: window.description ?? '',
        repeat: recurrence?.frequency ?? 'once',
        starts_at: recurrence ? '' : toLocalInput(window.starts_at),
        ends_at: recurrence ? '' : toLocalInput(window.ends_at),
        weekdays: recurrence?.frequency === 'weekly' ? recurrence.weekdays : [],
        day_of_month: recurrence?.frequency === 'monthly' ? String(recurrence.day_of_month) : '1',
        start_time: recurrence?.start_time ?? '02:00',
        duration_minutes: String(recurrence?.duration_minutes ?? 60),
        timezone: recurrence?.timezone ?? timeOptions().timeZone ?? 'UTC',
        until: recurrence?.until ?? '',
        all_monitors: window.all_monitors,
        monitor_ids: window.monitor_ids,
    };
}

function toNumber(value: string): number | null {
    return value.trim() === '' ? null : Number(value);
}

/** The schedule the form describes, for its preview; null while it is one-off or incomplete. */
function toRecurrence(data: MaintenanceWindowFormData): Recurrence | null {
    const duration = Number(data.duration_minutes);

    if (data.repeat === 'once' || !/^\d{2}:\d{2}$/.test(data.start_time) || !(duration > 0)) {
        return null;
    }

    const timing = {
        start_time: data.start_time,
        duration_minutes: duration,
        timezone: data.timezone || 'UTC',
        until: data.until || null,
    };

    switch (data.repeat) {
        case 'daily':
            return { ...timing, frequency: 'daily' };
        case 'weekly':
            return data.weekdays.length > 0 ? { ...timing, frequency: 'weekly', weekdays: data.weekdays } : null;
        case 'monthly':
            return { ...timing, frequency: 'monthly', day_of_month: Number(data.day_of_month) };
    }
}
