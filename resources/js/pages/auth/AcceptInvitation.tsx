import { Form, Head } from '@inertiajs/react';

import { Field } from '@/components/field';
import { Button } from '@/components/ui/button';
import { AuthLayout } from '@/layouts/auth-layout';
import { t } from '@/lib/i18n';

export default function AcceptInvitation({ email, token }: { email: string; token: string }) {
    return (
        <AuthLayout title={t('auth.invitation.title')} description={t('auth.invitation.description', { email })}>
            <Head title={t('auth.invitation.title')} />
            <Form
                action={`/join/${token}`}
                method="post"
                resetOnError={['password', 'password_confirmation']}
                className="grid gap-5"
            >
                {({ errors, processing }) => (
                    <>
                        <Field
                            name="name"
                            label={t('auth.invitation.name')}
                            error={errors.name}
                            autoComplete="name"
                            autoFocus
                            required
                        />
                        <Field
                            name="password"
                            passwordManager
                            type="password"
                            label={t('auth.invitation.password')}
                            hint={t('auth.invitation.passwordHint')}
                            error={errors.password}
                            autoComplete="new-password"
                            required
                        />
                        <Field
                            name="password_confirmation"
                            passwordManager
                            type="password"
                            label={t('auth.invitation.passwordConfirmation')}
                            error={errors.password_confirmation}
                            autoComplete="new-password"
                            required
                        />
                        <Button type="submit" disabled={processing}>
                            {t('auth.invitation.submit')}
                        </Button>
                    </>
                )}
            </Form>
        </AuthLayout>
    );
}
