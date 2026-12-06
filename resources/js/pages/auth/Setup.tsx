import { Form, Head } from '@inertiajs/react';

import { Field } from '@/components/field';
import { Button } from '@/components/ui/button';
import { AuthLayout } from '@/layouts/auth-layout';
import { t } from '@/lib/i18n';

export default function Setup() {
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
        </AuthLayout>
    );
}
