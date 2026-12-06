import { Form, Head, Link, usePage } from '@inertiajs/react';

import { Field } from '@/components/field';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Label } from '@/components/ui/label';
import { AuthLayout } from '@/layouts/auth-layout';
import { t } from '@/lib/i18n';

export default function Login() {
    const expired = (usePage().flash as { twoFactorExpired?: boolean } | undefined)?.twoFactorExpired === true;

    return (
        <AuthLayout title={t('auth.login.title')} description={t('auth.login.description')}>
            <Head title={t('auth.login.title')} />
            {expired && (
                <p
                    role="status"
                    className="mb-5 rounded-md border bg-surface-raised px-3 py-2 text-sm text-muted-foreground"
                >
                    {t('security.challenge.expired')}
                </p>
            )}
            <Form action="/login" method="post" resetOnError={['password']} className="grid gap-5">
                {({ errors, processing }) => (
                    <>
                        <Field
                            name="email"
                            passwordManager
                            type="email"
                            label={t('auth.login.email')}
                            error={errors.email}
                            autoComplete="username"
                            autoFocus
                            required
                        />
                        <Field
                            name="password"
                            passwordManager
                            type="password"
                            label={t('auth.login.password')}
                            error={errors.password}
                            autoComplete="current-password"
                            required
                        />
                        <div className="flex flex-wrap items-center justify-between gap-2">
                            <div className="flex items-center gap-2">
                                <Checkbox id="remember" name="remember" />
                                <Label htmlFor="remember" className="font-normal text-muted-foreground">
                                    {t('auth.login.remember')}
                                </Label>
                            </div>
                            <Link
                                href="/forgot-password"
                                className="text-sm text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
                            >
                                {t('auth.login.forgot')}
                            </Link>
                        </div>
                        <Button type="submit" disabled={processing}>
                            {t('auth.login.submit')}
                        </Button>
                    </>
                )}
            </Form>
        </AuthLayout>
    );
}
