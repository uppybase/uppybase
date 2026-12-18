import { Time } from '@/components/time';
import { router } from '@inertiajs/react';
import { DatabaseBackup, Download, KeyRound, TriangleAlert } from 'lucide-react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { BackupSettingsForm } from '@/components/backup-settings-form';
import { CopyField } from '@/components/copy-field';
import { Field } from '@/components/field';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogClose,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
    DialogTrigger,
} from '@/components/ui/dialog';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';
import { formatBytes } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { Backup, BackupSettings, BackupStatus } from '@/types/backups';

interface Props {
    settings: BackupSettings;
    backups: Backup[];
    /** Whether showing the recovery key also takes a two-factor code from this admin. */
    confirms_with_code: boolean;
}

export default function Backups({ settings, backups, confirms_with_code }: Props) {
    useLive(['backups']);

    return (
        <SettingsLayout title={t('backups.title')} description={t('backups.description')} action={<BackUpNow />}>
            <div role="note" className="flex gap-3 rounded-xl border border-status-degraded/40 bg-card p-4">
                <TriangleAlert className="mt-0.5 size-4 shrink-0 text-status-degraded" />
                <div className="grid gap-1">
                    <p className="text-sm font-medium">{t('backups.keyWarning.title')}</p>
                    <p className="text-sm text-muted-foreground">{t('backups.keyWarning.body')}</p>
                    <div className="mt-2">
                        <RecoveryKey confirmsWithCode={confirms_with_code} />
                    </div>
                </div>
            </div>

            <BackupSettingsForm
                settings={settings}
                action="/settings/backups/settings"
                submitLabel={t('backups.save')}
            />
            {settings.s3_enabled && <BucketTest />}
            <BackupList backups={backups} />
        </SettingsLayout>
    );
}

Backups.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

// The key comes straight from the request that confirmed who is asking, and is gone once the dialog closes.
function RecoveryKey({ confirmsWithCode }: { confirmsWithCode: boolean }) {
    const [open, setOpen] = useState(false);
    const [key, setKey] = useState<string | null>(null);
    const [password, setPassword] = useState('');
    const [code, setCode] = useState('');
    const [errors, setErrors] = useState<{ password?: string; code?: string }>({});
    const [processing, setProcessing] = useState(false);

    async function submit(event: FormEvent) {
        event.preventDefault();
        setProcessing(true);
        setErrors({});

        try {
            // A plain request rather than an Inertia visit: the answer is the key itself, not a page.
            const response = await fetch('/settings/backups/recovery-key', {
                method: 'POST',
                credentials: 'same-origin',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-XSRF-TOKEN': xsrfToken(),
                },
                body: JSON.stringify({ password, code: code === '' ? null : code }),
            });

            if (response.ok) {
                setKey(((await response.json()) as { key: string }).key);
                reset();
            } else if (response.status === 422) {
                const invalid = ((await response.json()) as { errors?: Record<string, string[]> }).errors ?? {};
                setErrors({ password: invalid.password?.[0], code: invalid.code?.[0] });
            } else {
                setErrors({
                    password: t(response.status === 429 ? 'backups.recoveryKey.tooMany' : 'backups.recoveryKey.failed'),
                });
            }
        } catch {
            setErrors({ password: t('backups.recoveryKey.failed') });
        } finally {
            setProcessing(false);
        }
    }

    function reset() {
        setPassword('');
        setCode('');
        setErrors({});
    }

    function toggle(next: boolean) {
        setOpen(next);

        if (!next) {
            setKey(null);
            reset();
        }
    }

    return (
        <Dialog open={open} onOpenChange={toggle}>
            <DialogTrigger asChild>
                <Button variant="outline" size="sm">
                    <KeyRound /> {t('backups.recoveryKey.show')}
                </Button>
            </DialogTrigger>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>{t('backups.recoveryKey.title')}</DialogTitle>
                    <DialogDescription>
                        {key ? t('backups.recoveryKey.shown') : t('backups.recoveryKey.confirm')}
                    </DialogDescription>
                </DialogHeader>
                {key ? (
                    <>
                        <CopyField value={key} label={t('backups.recoveryKey.copy')} />
                        <DialogFooter>
                            <DialogClose asChild>
                                <Button type="button">{t('backups.recoveryKey.done')}</Button>
                            </DialogClose>
                        </DialogFooter>
                    </>
                ) : (
                    <form onSubmit={submit} className="grid gap-5">
                        <Field
                            name="password"
                            passwordManager
                            type="password"
                            label={t('backups.recoveryKey.password')}
                            value={password}
                            error={errors.password}
                            onChange={(event) => setPassword(event.target.value)}
                            autoComplete="current-password"
                            autoFocus
                            required
                        />
                        {confirmsWithCode && (
                            <Field
                                name="code"
                                passwordManager
                                label={t('backups.recoveryKey.code')}
                                hint={t('backups.recoveryKey.codeHint')}
                                value={code}
                                error={errors.code}
                                onChange={(event) => setCode(event.target.value)}
                                autoComplete="one-time-code"
                                className="font-mono"
                                required
                            />
                        )}
                        <DialogFooter>
                            <DialogClose asChild>
                                <Button type="button" variant="ghost">
                                    {t('backups.recoveryKey.cancel')}
                                </Button>
                            </DialogClose>
                            <Button type="submit" disabled={processing}>
                                {t('backups.recoveryKey.submit')}
                            </Button>
                        </DialogFooter>
                    </form>
                )}
            </DialogContent>
        </Dialog>
    );
}

// The framework hands the CSRF token to scripts in this cookie; Inertia reads it the same way for its own requests.
function xsrfToken(): string {
    const cookie = document.cookie.split('; ').find((entry) => entry.startsWith('XSRF-TOKEN='));

    return cookie ? decodeURIComponent(cookie.slice('XSRF-TOKEN='.length)) : '';
}

function BucketTest() {
    const [testing, setTesting] = useState(false);

    function test() {
        router.post(
            '/settings/backups/bucket-test',
            {},
            { preserveScroll: true, onStart: () => setTesting(true), onFinish: () => setTesting(false) },
        );
    }

    return (
        <section className="flex flex-wrap items-center justify-between gap-4 rounded-xl border bg-card p-5">
            <div className="grid gap-1">
                <h2 className="text-sm font-semibold">{t('backups.bucketTest.title')}</h2>
                <p className="text-sm text-muted-foreground">{t('backups.bucketTest.description')}</p>
            </div>
            <Button variant="outline" onClick={test} disabled={testing}>
                {t('backups.bucketTest.run')}
            </Button>
        </section>
    );
}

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
                                    <Time value={backup.created_at} />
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
