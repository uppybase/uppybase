import { router, useForm } from '@inertiajs/react';
import { DatabaseBackup, Download, TriangleAlert } from 'lucide-react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { Field } from '@/components/field';
import { Section } from '@/components/section';
import { Segmented } from '@/components/segmented';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Label } from '@/components/ui/label';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';
import { keepErrorsInView } from '@/lib/form';
import { formatBytes, formatDateTime } from '@/lib/format';
import { t } from '@/lib/i18n';
import { dayName, daysOfWeek, timeZones } from '@/lib/maintenance';
import { cn } from '@/lib/utils';
import type { Backup, BackupFrequency, BackupSettings, BackupStatus } from '@/types/backups';
import type { DayOfWeek } from '@/types/maintenance';

interface Props {
    settings: BackupSettings;
    backups: Backup[];
}

export default function Backups({ settings, backups }: Props) {
    useLive(['backups']);

    return (
        <SettingsLayout title={t('backups.title')} description={t('backups.description')} action={<BackUpNow />}>
            <div role="note" className="flex gap-3 rounded-xl border border-status-degraded/40 bg-card p-4">
                <TriangleAlert className="mt-0.5 size-4 shrink-0 text-status-degraded" />
                <div className="grid gap-1">
                    <p className="text-sm font-medium">{t('backups.keyWarning.title')}</p>
                    <p className="text-sm text-muted-foreground">{t('backups.keyWarning.body')}</p>
                </div>
            </div>

            <SettingsForm settings={settings} />
            <BackupList backups={backups} />
        </SettingsLayout>
    );
}

Backups.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function BackUpNow() {
    const [starting, setStarting] = useState(false);

    function start() {
        router.post(
            '/settings/backups',
            {},
            {
                preserveScroll: true,
                onStart: () => setStarting(true),
                onFinish: () => setStarting(false),
            },
        );
    }

    return (
        <Button size="sm" onClick={start} disabled={starting}>
            <DatabaseBackup /> {t('backups.run')}
        </Button>
    );
}

const frequencies: { value: BackupFrequency; label: string }[] = [
    { value: 'off', label: t('backups.schedule.off') },
    { value: 'daily', label: t('backups.schedule.daily') },
    { value: 'weekly', label: t('backups.schedule.weekly') },
];

function SettingsForm({ settings }: { settings: BackupSettings }) {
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

        form.put('/settings/backups/settings', {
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

            <div className="flex justify-end">
                <Button type="submit" disabled={form.processing}>
                    {t('backups.save')}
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

const statusColors: Record<BackupStatus, string> = {
    pending: 'bg-status-paused',
    running: 'bg-status-maintenance',
    completed: 'bg-status-up',
    failed: 'bg-status-down',
};

function BackupList({ backups }: { backups: Backup[] }) {
    return (
        <section className="grid gap-3">
            <h2 className="text-sm font-semibold">{t('backups.list.title')}</h2>

            {backups.length === 0 ? (
                <div className="rounded-xl border border-dashed px-6 py-10 text-center text-sm text-muted-foreground">
                    {t('backups.list.empty')}
                </div>
            ) : (
                <ul className="divide-y rounded-xl border bg-card">
                    {backups.map((backup) => (
                        <li key={backup.id} className="flex flex-wrap items-center gap-4 px-5 py-4">
                            <div className="min-w-0 flex-1">
                                <div className="flex items-center gap-2 text-sm font-medium">
                                    <span
                                        className={cn(
                                            'size-2 shrink-0 rounded-full',
                                            statusColors[backup.status],
                                            backup.status === 'running' && 'animate-pulse',
                                        )}
                                    />
                                    {t(`backups.status.${backup.status}`)}
                                    <span className="font-normal text-muted-foreground">
                                        {t(`backups.destination.${backup.destination}`)}
                                    </span>
                                </div>
                                <div className="mt-1 flex flex-wrap gap-x-3 font-mono text-xs text-muted-foreground">
                                    <span>{formatDateTime(backup.created_at)}</span>
                                    {backup.size_bytes !== null && <span>{formatBytes(backup.size_bytes)}</span>}
                                </div>
                                {backup.error && (
                                    <p className="mt-1 text-sm break-words text-status-down">{backup.error}</p>
                                )}
                            </div>
                            {backup.status === 'completed' && (
                                <Button variant="outline" size="sm" asChild>
                                    <a href={`/settings/backups/${backup.id}/download`}>
                                        <Download /> {t('backups.list.download')}
                                    </a>
                                </Button>
                            )}
                        </li>
                    ))}
                </ul>
            )}

            <p className="text-sm text-muted-foreground">{t('backups.list.restoreHint')}</p>
        </section>
    );
}
