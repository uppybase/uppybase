import { useForm } from '@inertiajs/react';
import type { FormEvent, ReactNode } from 'react';

import { Field } from '@/components/field';
import { Section } from '@/components/section';
import { Segmented } from '@/components/segmented';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Label } from '@/components/ui/label';
import { keepErrorsInView } from '@/lib/form';
import { t } from '@/lib/i18n';
import { dayName, daysOfWeek, timeZones } from '@/lib/maintenance';
import type { BackupFrequency, BackupSettings } from '@/types/backups';
import type { DayOfWeek } from '@/types/maintenance';

const frequencies: { value: BackupFrequency; label: string }[] = [
    { value: 'off', label: t('backups.schedule.off') },
    { value: 'daily', label: t('backups.schedule.daily') },
    { value: 'weekly', label: t('backups.schedule.weekly') },
];

interface Props {
    settings: BackupSettings;
    action: string;
    submitLabel: string;
    /** Sits beside the submit button, such as a way to skip the form. */
    secondary?: ReactNode;
}

export function BackupSettingsForm({ settings, action, submitLabel, secondary }: Props) {
    // Until a schedule is chosen the stored zone is only a placeholder, so the browser's is a better start.
    const untouched = settings.frequency === 'off' && settings.timezone === 'UTC';
    const form = useForm({
        frequency: settings.frequency,
        run_at: settings.run_at,
        weekday: settings.weekday,
        timezone: untouched ? Intl.DateTimeFormat().resolvedOptions().timeZone : settings.timezone,
        keep: String(settings.keep),
        local_enabled: settings.local_enabled,
        s3_enabled: settings.s3_enabled,
        s3_bucket: settings.s3_bucket ?? '',
        s3_region: settings.s3_region ?? '',
        s3_endpoint: settings.s3_endpoint ?? '',
        s3_access_key_id: settings.s3_access_key_id ?? '',
        s3_secret_access_key: '',
        s3_path_style: settings.s3_path_style,
    });
    const { data, errors } = form;

    function submit(event: FormEvent) {
        event.preventDefault();

        form.put(action, {
            ...keepErrorsInView,
            onSuccess: () => form.setData('s3_secret_access_key', ''),
        });
    }

    const text = (
        name: 'run_at' | 'timezone' | 'keep' | 's3_bucket' | 's3_region' | 's3_endpoint' | 's3_access_key_id',
    ) => ({
        name,
        value: data[name],
        error: errors[name],
        onChange: (event: { target: { value: string } }) => form.setData(name, event.target.value),
    });

    return (
        <form onSubmit={submit} className="grid gap-6">
            <Section title={t('backups.schedule.title')} description={t('backups.schedule.description')}>
                <div className="grid justify-items-start gap-2">
                    <Segmented
                        label={t('backups.schedule.frequency')}
                        value={data.frequency}
                        options={frequencies}
                        onChange={(frequency) => form.setData('frequency', frequency)}
                    />
                    {errors.frequency && <p className="text-sm text-destructive">{errors.frequency}</p>}
                </div>

                {data.frequency !== 'off' && (
                    <div className="grid gap-4 sm:grid-cols-3">
                        {data.frequency === 'weekly' && (
                            <div className="grid content-start gap-2">
                                <Label htmlFor="weekday">{t('backups.schedule.weekday')}</Label>
                                <select
                                    id="weekday"
                                    name="weekday"
                                    value={data.weekday}
                                    onChange={(event) => form.setData('weekday', event.target.value as DayOfWeek)}
                                    className="h-9 rounded-md border border-input bg-transparent px-3 text-sm shadow-xs outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                >
                                    {daysOfWeek.map((day) => (
                                        <option key={day} value={day}>
                                            {dayName(day)}
                                        </option>
                                    ))}
                                </select>
                            </div>
                        )}
                        <Field {...text('run_at')} type="time" label={t('backups.schedule.time')} />
                        <Field
                            {...text('timezone')}
                            label={t('backups.schedule.timezone')}
                            list="backup-time-zones"
                            autoComplete="off"
                            spellCheck={false}
                        />
                        <datalist id="backup-time-zones">
                            {timeZones().map((zone) => (
                                <option key={zone} value={zone} />
                            ))}
                        </datalist>
                    </div>
                )}

                <Field
                    {...text('keep')}
                    type="number"
                    min={1}
                    max={365}
                    className="max-w-28"
                    label={t('backups.schedule.keep')}
                    hint={t('backups.schedule.keepHint')}
                />
            </Section>

            <Section title={t('backups.destinations.title')}>
                <Toggle
                    id="local_enabled"
                    label={t('backups.destinations.local')}
                    hint={t('backups.destinations.localHint')}
                    checked={data.local_enabled}
                    onChange={(checked) => form.setData('local_enabled', checked)}
                />
                <Toggle
                    id="s3_enabled"
                    label={t('backups.destinations.s3')}
                    hint={t('backups.destinations.s3Hint')}
                    checked={data.s3_enabled}
                    onChange={(checked) => form.setData('s3_enabled', checked)}
                />

                {data.s3_enabled && (
                    <>
                        <div className="grid gap-4 sm:grid-cols-2">
                            <Field
                                {...text('s3_bucket')}
                                label={t('backups.destinations.bucket')}
                                className="font-mono"
                                autoComplete="off"
                            />
                            <Field
                                {...text('s3_region')}
                                label={t('backups.destinations.region')}
                                placeholder="us-east-1"
                                className="font-mono"
                                autoComplete="off"
                            />
                        </div>
                        <Field
                            {...text('s3_endpoint')}
                            type="url"
                            label={t('backups.destinations.endpoint')}
                            hint={t('backups.destinations.endpointHint')}
                            placeholder="https://s3.example.com"
                            className="font-mono"
                        />
                        <div className="grid gap-4 sm:grid-cols-2">
                            <Field
                                {...text('s3_access_key_id')}
                                label={t('backups.destinations.accessKeyId')}
                                className="font-mono"
                                autoComplete="off"
                            />
                            <Field
                                name="s3_secret_access_key"
                                type="password"
                                label={t('backups.destinations.secretAccessKey')}
                                hint={settings.s3_has_secret ? t('backups.destinations.secretStored') : undefined}
                                placeholder={settings.s3_has_secret ? '••••••••' : undefined}
                                className="font-mono"
                                autoComplete="new-password"
                                value={data.s3_secret_access_key}
                                error={errors.s3_secret_access_key}
                                onChange={(event) => form.setData('s3_secret_access_key', event.target.value)}
                            />
                        </div>
                        <Toggle
                            id="s3_path_style"
                            label={t('backups.destinations.pathStyle')}
                            hint={t('backups.destinations.pathStyleHint')}
                            checked={data.s3_path_style}
                            onChange={(checked) => form.setData('s3_path_style', checked)}
                        />
                    </>
                )}
            </Section>

            <div className="flex items-center justify-end gap-3">
                {secondary}
                <Button type="submit" disabled={form.processing}>
                    {submitLabel}
                </Button>
            </div>
        </form>
    );
}

function Toggle({
    id,
    label,
    hint,
    checked,
    onChange,
}: {
    id: string;
    label: string;
    hint: string;
    checked: boolean;
    onChange: (checked: boolean) => void;
}) {
    return (
        <div className="flex items-start gap-2">
            <Checkbox
                id={id}
                checked={checked}
                onCheckedChange={(next) => onChange(next === true)}
                className="mt-0.5"
            />
            <div className="grid gap-1">
                <Label htmlFor={id}>{label}</Label>
                <p className="text-sm text-muted-foreground">{hint}</p>
            </div>
        </div>
    );
}
