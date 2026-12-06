import { Form, Head, Link, usePage } from '@inertiajs/react';

import { Field } from '@/components/field';
import { Button } from '@/components/ui/button';
import { AuthLayout } from '@/layouts/auth-layout';
import { t } from '@/lib/i18n';

export default function ForgotPassword() {
    const sent = (usePage().flash as { resetLinkSent?: boolean } | undefined)?.resetLinkSent === true;

    return (
        <AuthLayout title={t('auth.forgot.title')} description={t('auth.forgot.description')}>
            <Head title={t('auth.forgot.title')} />
            {sent && (
                <p
                    role="status"
                    className="mb-5 rounded-md border bg-surface-raised px-3 py-2 text-sm text-muted-foreground"
                >
                    {t('auth.forgot.sent')}
                </p>
            )}
            <Form action="/forgot-password" method="post" resetOnSuccess className="grid gap-5">
                {({ errors, processing }) => (
                    <>
                        <Field
                            name="email"
                            passwordManager
                            type="email"
                            label={t('auth.forgot.email')}
                            error={errors.email}
                            autoComplete="username"
                            autoFocus
                            required
                        />
                        <Button type="submit" disabled={processing}>
                            {t('auth.forgot.submit')}
                        </Button>
                        <Link
                            href="/login"
                            className="justify-self-center text-sm text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
                        >
                            {t('auth.forgot.back')}
                        </Link>
                    </>
                )}
            </Form>
        </AuthLayout>
    );
}
