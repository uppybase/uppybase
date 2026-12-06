import { Form, Head, Link } from '@inertiajs/react';

import { Field } from '@/components/field';
import { Button } from '@/components/ui/button';
import { AuthLayout } from '@/layouts/auth-layout';
import { t } from '@/lib/i18n';

interface Props {
    token: string;
    email: string;
    expired: boolean;
}

export default function ResetPassword({ token, email, expired }: Props) {
    if (expired) {
        return (
            <AuthLayout title={t('auth.reset.expiredTitle')} description={t('auth.reset.expiredDescription')}>
                <Head title={t('auth.reset.expiredTitle')} />
                <div className="grid gap-5">
                    <Button asChild>
                        <Link href="/forgot-password">{t('auth.reset.requestNew')}</Link>
                    </Button>
                    <Link
                        href="/login"
                        className="justify-self-center text-sm text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
                    >
                        {t('auth.forgot.back')}
                    </Link>
                </div>
            </AuthLayout>
        );
    }

    return (
        <AuthLayout title={t('auth.reset.title')} description={t('auth.reset.description')}>
            <Head title={t('auth.reset.title')} />
            <Form
                action="/reset-password"
                method="post"
                resetOnError={['password', 'password_confirmation']}
                className="grid gap-5"
            >
                {({ errors, processing }) => (
                    <>
                        <input type="hidden" name="token" value={token} />
                        <Field
                            name="email"
                            passwordManager
                            type="email"
                            label={t('auth.reset.email')}
                            error={errors.email}
                            defaultValue={email}
                            autoComplete="username"
                            readOnly
                        />
                        <Field
                            name="password"
                            passwordManager
                            type="password"
                            label={t('auth.reset.password')}
                            hint={t('auth.reset.passwordHint')}
                            error={errors.password}
                            autoComplete="new-password"
                            autoFocus
                            required
                        />
                        <Field
                            name="password_confirmation"
                            passwordManager
                            type="password"
                            label={t('auth.reset.passwordConfirmation')}
                            error={errors.password_confirmation}
                            autoComplete="new-password"
                            required
                        />
                        <Button type="submit" disabled={processing}>
                            {t('auth.reset.submit')}
                        </Button>
                    </>
                )}
            </Form>
        </AuthLayout>
    );
}
