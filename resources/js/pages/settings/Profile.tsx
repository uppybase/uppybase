import { useForm, usePage } from '@inertiajs/react';
import type { FormEvent, ReactNode } from 'react';

import { Field } from '@/components/field';
import { Section } from '@/components/section';
import { Segmented } from '@/components/segmented';
import { TimeZoneField } from '@/components/time-zone-field';
import { Button } from '@/components/ui/button';
import { Label } from '@/components/ui/label';
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';
import { isTimeZone, timeOptionsFor, type Clock } from '@/lib/format';
import { keepErrorsInView } from '@/lib/form';
import { t } from '@/lib/i18n';
import { deviceTimeZone } from '@/lib/maintenance';
import type { AuthUser, SharedProps, StartPage } from '@/types';

export default function Profile() {
    const user = usePage<SharedProps>().props.auth.user;
    const form = useForm({ name: user?.name ?? '', email: user?.email ?? '' });

    function submit(event: FormEvent) {
        event.preventDefault();

        form.put('/settings/profile', keepErrorsInView);
    }

    return (
        <SettingsLayout title={t('profile.title')} description={t('profile.description')}>
            <div className="grid gap-6">
                <form onSubmit={submit}>
                    <Section title={t('profile.details')}>
                        <Field
                            name="name"
                            label={t('profile.name')}
                            value={form.data.name}
                            error={form.errors.name}
                            onChange={(event) => form.setData('name', event.target.value)}
                            autoComplete="name"
                            required
                        />
                        <Field
                            name="email"
                            type="email"
                            label={t('profile.email')}
                            hint={t('profile.emailHint')}
                            value={form.data.email}
                            error={form.errors.email}
                            onChange={(event) => form.setData('email', event.target.value)}
                            autoComplete="email"
                            required
                        />
                        <div>
                            <Button type="submit" disabled={form.processing}>
                                {t('profile.save')}
                            </Button>
                        </div>
                    </Section>
                </form>
                <DisplayPreferences user={user} />
            </div>
        </SettingsLayout>
    );
}

Profile.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

const clocks: Clock[] = ['auto', '12h', '24h'];
const startPages: StartPage[] = ['dashboard', 'monitors', 'services', 'incidents'];

/** What this person chose for themself: how times are shown and where signing in leads. Nobody else is affected. */
function DisplayPreferences({ user }: { user: AuthUser | null }) {
    const form = useForm({
        timezone: user?.timezone ?? '',
        clock: user?.clock ?? ('auto' as Clock),
        start_page: user?.start_page ?? ('dashboard' as StartPage),
    });
    const { data, errors } = form;
    // The example follows the form, so the choice can be judged before it is saved.
    const example = new Intl.DateTimeFormat(
        typeof document === 'undefined' ? 'en' : document.documentElement.lang || 'en',
        {
            dateStyle: 'medium',
            timeStyle: 'short',
            ...timeOptionsFor({ ...data, timezone: isTimeZone(data.timezone) ? data.timezone : null }),
        },
    ).format(new Date());

    function submit(event: FormEvent) {
        event.preventDefault();

        form.put('/settings/profile/display', { ...keepErrorsInView, preserveScroll: true });
    }

    return (
        <form onSubmit={submit}>
            <Section title={t('profile.display.title')} description={t('profile.display.description')}>
                <TimeZoneField
                    name="timezone"
                    label={t('profile.display.timezone')}
                    hint={t('profile.display.timezoneHint', { zone: deviceTimeZone() })}
                    value={data.timezone}
                    emptyLabel={t('profile.display.timezoneDevice')}
                    error={errors.timezone}
                    onChange={(zone) => form.setData('timezone', zone)}
                />
                <div className="grid justify-items-start gap-2">
                    <Label>{t('profile.display.clock')}</Label>
                    <Segmented
                        label={t('profile.display.clock')}
                        value={data.clock}
                        options={clocks.map((clock) => ({ value: clock, label: t(`profile.display.clocks.${clock}`) }))}
                        onChange={(clock) => form.setData('clock', clock)}
                    />
                    {errors.clock && <p className="text-sm text-destructive">{errors.clock}</p>}
                </div>
                <p className="text-sm text-muted-foreground">
                    {t('profile.display.example')} <span className="font-mono text-foreground">{example}</span>
                </p>
                <div className="grid justify-items-start gap-2">
                    <Label>{t('profile.display.startPage')}</Label>
                    <Segmented
                        label={t('profile.display.startPage')}
                        value={data.start_page}
                        options={startPages.map((page) => ({
                            value: page,
                            label: t(`profile.display.startPages.${page}`),
                        }))}
                        onChange={(page) => form.setData('start_page', page)}
                    />
                    <p className="text-sm text-muted-foreground">{t('profile.display.startPageHint')}</p>
                    {errors.start_page && <p className="text-sm text-destructive">{errors.start_page}</p>}
                </div>
                <div>
                    <Button type="submit" disabled={form.processing}>
                        {t('profile.save')}
                    </Button>
                </div>
            </Section>
        </form>
    );
}
