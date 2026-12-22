import { Form, Head } from '@inertiajs/react';
import { ArrowLeft, Truck } from 'lucide-react';
import { useState, type FormEvent } from 'react';

import { Field } from '@/components/field';
import { TakeoverProgress, isFinished, useTakeoverProgress } from '@/components/takeover-progress';
import { Button } from '@/components/ui/button';
import { AuthLayout } from '@/layouts/auth-layout';
import { t } from '@/lib/i18n';
import { xsrfToken } from '@/lib/xsrf';

export default function Setup() {
    const [moving, setMoving] = useState(false);

    if (moving) {
        return <Moving onBack={() => setMoving(false)} />;
    }

    return (
        <AuthLayout title={t('auth.setup.title')} description={t('auth.setup.description')}>
            <Head title={t('auth.setup.title')} />
            <Form
                action="/setup"
                method="post"
                resetOnError={['password', 'password_confirmation']}
                className="grid gap-5"
            >
                {({ errors, processing }) => (
                    <>
                        <Field
                            name="name"
                            label={t('auth.setup.name')}
                            error={errors.name}
                            autoComplete="name"
                            autoFocus
                            required
                        />
                        <Field
                            name="email"
                            passwordManager
                            type="email"
                            label={t('auth.setup.email')}
                            error={errors.email}
                            autoComplete="username"
                            required
                        />
                        <Field
                            name="password"
                            passwordManager
                            type="password"
                            label={t('auth.setup.password')}
                            hint={t('auth.setup.passwordHint')}
                            error={errors.password}
                            autoComplete="new-password"
                            required
                        />
                        <Field
                            name="password_confirmation"
                            passwordManager
                            type="password"
                            label={t('auth.setup.passwordConfirmation')}
                            error={errors.password_confirmation}
                            autoComplete="new-password"
                            required
                        />
                        <Button type="submit" disabled={processing}>
                            {t('auth.setup.submit')}
                        </Button>
                    </>
                )}
            </Form>
            <div className="mt-6 border-t pt-4">
                <Button type="button" variant="ghost" size="sm" className="w-full" onClick={() => setMoving(true)}>
                    <Truck /> {t('auth.setup.move.choose')}
                </Button>
            </div>
        </AuthLayout>
    );
}

/** A fresh installation that becomes a copy of another server, in place of getting its first admin. */
function Moving({ onBack }: { onBack: () => void }) {
    const [address, setAddress] = useState('');
    const [code, setCode] = useState('');
    const [errors, setErrors] = useState<{ address?: string; code?: string }>({});
    const [processing, setProcessing] = useState(false);
    const [started, setStarted] = useState(false);
    const progress = useTakeoverProgress(started);
    const finished = isFinished(progress);

    async function submit(event: FormEvent) {
        event.preventDefault();
        setProcessing(true);
        setErrors({});

        try {
            // A plain request rather than an Inertia visit: what follows is watched from this page, while
            // the copy replaces the very tables a visit would read.
            const response = await fetch('/setup/move', {
                method: 'POST',
                credentials: 'same-origin',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-XSRF-TOKEN': xsrfToken(),
                },
                body: JSON.stringify({ address, code }),
            });

            if (response.ok) {
                setCode('');
                setStarted(true);
            } else if (response.status === 422) {
                const invalid = ((await response.json()) as { errors?: Record<string, string[]> }).errors ?? {};
                setErrors({ address: invalid.address?.[0], code: invalid.code?.[0] });
            } else {
                setErrors({
                    address: t(response.status === 429 ? 'auth.setup.move.tooMany' : 'auth.setup.move.failed'),
                });
            }
        } catch {
            setErrors({ address: t('auth.setup.move.failed') });
        } finally {
            setProcessing(false);
        }
    }

    if (started) {
        const copied = progress?.step === 'done';

        return (
            <AuthLayout
                title={t(copied ? 'auth.setup.move.doneTitle' : 'auth.setup.move.runningTitle')}
                description={t(copied ? 'auth.setup.move.doneDescription' : 'auth.setup.move.runningDescription')}
            >
                <Head title={t('auth.setup.move.title')} />
                <div className="grid gap-5">
                    <TakeoverProgress progress={progress} from={address} />
                    {copied && (
                        <Button asChild>
                            <a href="/login">{t('auth.setup.move.signIn')}</a>
                        </Button>
                    )}
                    {finished && !copied && (
                        <Button type="button" variant="outline" onClick={() => setStarted(false)}>
                            {t('auth.setup.move.retry')}
                        </Button>
                    )}
                </div>
            </AuthLayout>
        );
    }

    return (
        <AuthLayout title={t('auth.setup.move.title')} description={t('auth.setup.move.description')}>
            <Head title={t('auth.setup.move.title')} />
            <form onSubmit={submit} className="grid gap-5">
                <Field
                    name="address"
                    type="url"
                    label={t('auth.setup.move.address')}
                    hint={t('auth.setup.move.addressHint')}
                    placeholder="https://status.example.com"
                    value={address}
                    error={errors.address}
                    onChange={(event) => setAddress(event.target.value)}
                    autoComplete="off"
                    autoFocus
                    required
                />
                <Field
                    name="code"
                    label={t('auth.setup.move.code')}
                    hint={t('auth.setup.move.codeHint')}
                    value={code}
                    error={errors.code}
                    onChange={(event) => setCode(event.target.value)}
                    autoComplete="off"
                    className="font-mono"
                    required
                />
                <Button type="submit" disabled={processing}>
                    {t('auth.setup.move.submit')}
                </Button>
                <Button type="button" variant="ghost" size="sm" onClick={onBack}>
                    <ArrowLeft /> {t('auth.setup.move.back')}
                </Button>
            </form>
        </AuthLayout>
    );
}
