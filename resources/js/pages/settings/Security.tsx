import { router, useForm } from '@inertiajs/react';
import { ShieldCheck } from 'lucide-react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { CodeField } from '@/components/code-field';
import { CopyField } from '@/components/copy-field';
import { Field } from '@/components/field';
import { Section } from '@/components/section';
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
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';
import { keepErrorsInView } from '@/lib/form';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { TwoFactorSetup, TwoFactorStatus } from '@/types/security';

type ShowCodes = (codes: string[]) => void;

interface Page {
    flash?: unknown;
}

// Recovery codes and the setup secret only exist in the response to the request that made them...
function flashed<T>(page: Page, key: string): T | null {
    return ((page.flash as Record<string, unknown> | undefined)?.[key] as T | undefined) ?? null;
}

export default function Security({ two_factor }: { two_factor: TwoFactorStatus }) {
    const [recoveryCodes, setRecoveryCodes] = useState<string[] | null>(null);

    return (
        <SettingsLayout title={t('security.title')} description={t('security.description')}>
            <ChangePassword />

            <section className="flex flex-wrap items-start gap-4 rounded-xl border bg-card p-5">
                <span className="flex size-9 items-center justify-center rounded-lg bg-brand-soft text-brand">
                    <ShieldCheck className="size-4" />
                </span>
                <div className="grid min-w-0 flex-1 basis-64 gap-1">
                    <div className="flex items-center gap-2">
                        <h2 className="text-sm font-semibold">{t('security.twoFactor.title')}</h2>
                        <span
                            className={cn(
                                'rounded-full border px-1.5 text-[11px]',
                                two_factor.enabled ? 'border-status-up/40 text-status-up' : 'text-muted-foreground',
                            )}
                        >
                            {two_factor.enabled ? t('security.twoFactor.on') : t('security.twoFactor.off')}
                        </span>
                    </div>
                    <p className="text-sm text-muted-foreground">
                        {two_factor.enabled
                            ? t('security.twoFactor.enabledDescription')
                            : t('security.twoFactor.disabledDescription')}
                    </p>
                    {two_factor.enabled && (
                        <p className="text-xs text-subtle">
                            {t('security.twoFactor.recoveryCodesLeft', { count: two_factor.recovery_codes_left })}
                        </p>
                    )}
                </div>
                <div className="flex flex-wrap gap-2">
                    {two_factor.enabled ? (
                        <>
                            <PasswordDialog kind="regenerate" onCodes={setRecoveryCodes} />
                            <PasswordDialog kind="disable" />
                        </>
                    ) : (
                        <EnableDialog onCodes={setRecoveryCodes} />
                    )}
                </div>
            </section>

            <RecoveryCodesDialog codes={recoveryCodes} onClose={() => setRecoveryCodes(null)} />
        </SettingsLayout>
    );
}

Security.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function ChangePassword() {
    const form = useForm({ current_password: '', password: '', password_confirmation: '' });

    function submit(event: FormEvent) {
        event.preventDefault();

        form.put('/settings/security/password', {
            ...keepErrorsInView,
            onSuccess: () => form.reset(),
            onError: (errors) => {
                form.reset('password', 'password_confirmation');

                if (errors.current_password) {
                    form.reset('current_password');
                }

                keepErrorsInView.onError();
            },
        });
    }

    return (
        <form onSubmit={submit}>
            <Section title={t('security.changePassword.title')} description={t('security.changePassword.description')}>
                <Field
                    name="current_password"
                    passwordManager
                    type="password"
                    label={t('security.changePassword.current')}
                    value={form.data.current_password}
                    error={form.errors.current_password}
                    onChange={(event) => form.setData('current_password', event.target.value)}
                    autoComplete="current-password"
                    required
                />
                <Field
                    name="password"
                    passwordManager
                    type="password"
                    label={t('security.changePassword.new')}
                    hint={t('security.changePassword.hint')}
                    value={form.data.password}
                    error={form.errors.password}
                    onChange={(event) => form.setData('password', event.target.value)}
                    autoComplete="new-password"
                    required
                />
                <Field
                    name="password_confirmation"
                    passwordManager
                    type="password"
                    label={t('security.changePassword.confirmation')}
                    value={form.data.password_confirmation}
                    error={form.errors.password_confirmation}
                    onChange={(event) => form.setData('password_confirmation', event.target.value)}
                    autoComplete="new-password"
                    required
                />
                <div>
                    <Button type="submit" disabled={form.processing}>
                        {t('security.changePassword.submit')}
                    </Button>
                </div>
            </Section>
        </form>
    );
}

function EnableDialog({ onCodes }: { onCodes: ShowCodes }) {
    const [setup, setSetup] = useState<TwoFactorSetup | null>(null);
    const [starting, setStarting] = useState(false);
    const form = useForm({ code: '' });

    function start() {
        router.post(
            '/settings/security/two-factor',
            {},
            {
                preserveScroll: true,
                preserveState: true,
                onStart: () => setStarting(true),
                onFinish: () => setStarting(false),
                onSuccess: (page) => setSetup(flashed<TwoFactorSetup>(page, 'twoFactorSetup')),
            },
        );
    }

    function confirm(event: FormEvent) {
        event.preventDefault();

        form.post('/settings/security/two-factor/confirmation', {
            preserveScroll: true,
            preserveState: true,
            onSuccess: (page) => {
                close();
                onCodes(flashed<string[]>(page, 'recoveryCodes') ?? []);
            },
        });
    }

    function close() {
        setSetup(null);
        form.reset();
        form.clearErrors();
    }

    return (
        <>
            <Button size="sm" onClick={start} disabled={starting}>
                {t('security.twoFactor.enable')}
            </Button>
            <Dialog open={setup !== null} onOpenChange={(open) => !open && close()}>
                <DialogContent>
                    <DialogHeader>
                        <DialogTitle>{t('security.setup.title')}</DialogTitle>
                        <DialogDescription>{t('security.setup.description')}</DialogDescription>
                    </DialogHeader>

                    {setup && (
                        <form onSubmit={confirm} className="grid gap-5">
                            <div className="flex justify-center">
                                <img
                                    src={setup.qr_code}
                                    alt={t('security.setup.qrAlt')}
                                    width={192}
                                    height={192}
                                    className="rounded-lg border bg-white p-2"
                                />
                            </div>
                            <div className="grid gap-2">
                                <span className="text-xs text-muted-foreground">{t('security.setup.manual')}</span>
                                <CopyField value={setup.secret} />
                            </div>
                            <CodeField
                                name="code"
                                label={t('security.setup.code')}
                                value={form.data.code}
                                error={form.errors.code}
                                onChange={(event) => form.setData('code', event.target.value)}
                                autoFocus
                                required
                            />
                            <DialogFooter>
                                <DialogClose asChild>
                                    <Button type="button" variant="ghost">
                                        {t('security.setup.cancel')}
                                    </Button>
                                </DialogClose>
                                <Button type="submit" disabled={form.processing}>
                                    {t('security.setup.confirm')}
                                </Button>
                            </DialogFooter>
                        </form>
                    )}
                </DialogContent>
            </Dialog>
        </>
    );
}

function PasswordDialog({ kind, onCodes }: { kind: 'disable' | 'regenerate'; onCodes?: ShowCodes }) {
    const [open, setOpen] = useState(false);
    const form = useForm({ password: '' });
    const disable = kind === 'disable';

    function submit(event: FormEvent) {
        event.preventDefault();

        const options = {
            preserveScroll: true,
            preserveState: true,
            onSuccess: (page: Page) => {
                toggle(false);
                onCodes?.(flashed<string[]>(page, 'recoveryCodes') ?? []);
            },
        };

        if (disable) {
            form.delete('/settings/security/two-factor', options);
        } else {
            form.post('/settings/security/recovery-codes', options);
        }
    }

    function toggle(next: boolean) {
        setOpen(next);

        if (!next) {
            form.reset();
            form.clearErrors();
        }
    }

    return (
        <Dialog open={open} onOpenChange={toggle}>
            <DialogTrigger asChild>
                <Button variant="outline" size="sm">
                    {disable ? t('security.twoFactor.disable') : t('security.twoFactor.regenerate')}
                </Button>
            </DialogTrigger>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>
                        {disable ? t('security.password.disableTitle') : t('security.password.regenerateTitle')}
                    </DialogTitle>
                    <DialogDescription>
                        {disable
                            ? t('security.password.disableDescription')
                            : t('security.password.regenerateDescription')}
                    </DialogDescription>
                </DialogHeader>
                <form onSubmit={submit} className="grid gap-5">
                    <Field
                        name="password"
                        passwordManager
                        type="password"
                        label={t('security.password.label')}
                        value={form.data.password}
                        error={form.errors.password}
                        onChange={(event) => form.setData('password', event.target.value)}
                        autoComplete="current-password"
                        autoFocus
                        required
                    />
                    <DialogFooter>
                        <DialogClose asChild>
                            <Button type="button" variant="ghost">
                                {t('security.password.cancel')}
                            </Button>
                        </DialogClose>
                        <Button type="submit" variant={disable ? 'destructive' : 'default'} disabled={form.processing}>
                            {disable ? t('security.password.disableSubmit') : t('security.password.regenerateSubmit')}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

function RecoveryCodesDialog({ codes, onClose }: { codes: string[] | null; onClose: () => void }) {
    return (
        <Dialog open={codes !== null && codes.length > 0} onOpenChange={(open) => !open && onClose()}>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>{t('security.recovery.title')}</DialogTitle>
                    <DialogDescription>{t('security.recovery.description')}</DialogDescription>
                </DialogHeader>
                <CopyField multiline label={t('security.recovery.copy')} value={(codes ?? []).join('\n')} />
                <DialogFooter>
                    <DialogClose asChild>
                        <Button>{t('security.recovery.done')}</Button>
                    </DialogClose>
                </DialogFooter>
            </DialogContent>
        </Dialog>
    );
}
