import { Link, useForm } from '@inertiajs/react';
import { ArrowDown, ArrowUp } from 'lucide-react';
import type { FormEvent } from 'react';

import { Field } from '@/components/field';
import { MonitorChecklist } from '@/components/monitor-checklist';
import { PageServicesField } from '@/components/page-services-field';
import { Section } from '@/components/section';
import { Segmented } from '@/components/segmented';
import { SubscriptionsField } from '@/components/subscriptions-field';
import { TextAreaField } from '@/components/text-area-field';
import { Button } from '@/components/ui/button';
import { WithTooltip } from '@/components/ui/tooltip';
import { WindowedList } from '@/components/windowed-list';
import { Checkbox } from '@/components/ui/checkbox';
import { Label } from '@/components/ui/label';
import { keepErrorsInView } from '@/lib/form';
import { t } from '@/lib/i18n';
import type { MonitorOption, PageServiceOption, PageTheme, StatusPageFormData } from '@/types';

const themes = ['auto', 'light', 'dark'] as const;

/** What a monitor measures in the list that orders them, until it has been drawn. */
const PLACED_HEIGHT = 45;

interface Props {
    page: StatusPageFormData;
    monitors: MonitorOption[];
    services: PageServiceOption[];
    appHost: string;
    mailConfigured: boolean;
    submitLabel: string;
}

export function StatusPageForm({ page, monitors, services, appHost, mailConfigured, submitLabel }: Props) {
    const form = useForm<StatusPageFormData>({
        ...page,
        description: page.description ?? '',
        custom_domain: page.custom_domain ?? '',
        logo_url: page.logo_url ?? '',
        footer_text: page.footer_text ?? '',
    });
    const { data, errors } = form;
    const domain = data.custom_domain?.trim().toLowerCase();

    function submit(event: FormEvent) {
        event.preventDefault();

        if (page.id) {
            form.put(`/status-pages/${page.id}`, keepErrorsInView);
        } else {
            form.post('/status-pages', keepErrorsInView);
        }
    }

    function move(index: number, by: -1 | 1) {
        const ids = [...data.monitor_ids];
        [ids[index], ids[index + by]] = [ids[index + by], ids[index]];

        form.setData('monitor_ids', ids);
    }

    const known = new Map(monitors.map((monitor) => [monitor.id, monitor]));
    const placed = data.monitor_ids.flatMap((id) => known.get(id) ?? []).map((monitor, index) => ({ monitor, index }));

    function rename(name: string) {
        // The address follows the name until someone edits it by hand; existing pages keep theirs.
        const follows = !page.id && data.slug === slugify(data.name);

        form.setData({ ...data, name, slug: follows ? slugify(name) : data.slug });
    }

    return (
        <form onSubmit={submit} className="grid gap-6">
            <Section title={t('statusPages.form.details')}>
                <Field
                    name="name"
                    label={t('statusPages.form.name')}
                    placeholder={t('statusPages.form.namePlaceholder')}
                    value={data.name}
                    error={errors.name}
                    onChange={(event) => rename(event.target.value)}
                />
                <div className="relative">
                    <Field
                        name="slug"
                        label={t('statusPages.form.slug')}
                        hint={t('statusPages.form.slugHint')}
                        value={data.slug}
                        error={errors.slug}
                        onChange={(event) =>
                            form.setData('slug', event.target.value.toLowerCase().replace(/[^a-z0-9-]+/g, '-'))
                        }
                        className="pl-[4.9rem] font-mono"
                    />
                    <span className="pointer-events-none absolute top-[2.05rem] left-3 font-mono text-sm text-subtle">
                        /status/
                    </span>
                </div>
                <Field
                    name="description"
                    label={t('statusPages.form.description')}
                    hint={t('statusPages.form.descriptionHint')}
                    value={data.description ?? ''}
                    error={errors.description}
                    onChange={(event) => form.setData('description', event.target.value)}
                />
                <div className="flex items-start gap-2">
                    <Checkbox
                        id="published"
                        checked={data.published}
                        onCheckedChange={(checked) => form.setData('published', checked === true)}
                        className="mt-0.5"
                    />
                    <div className="grid gap-1">
                        <Label htmlFor="published">{t('statusPages.form.published')}</Label>
                        <p className="text-sm text-muted-foreground">{t('statusPages.form.publishedHint')}</p>
                    </div>
                </div>
            </Section>

            {services.length > 0 && (
                <Section title={t('statusPages.services.title')} description={t('statusPages.services.hint')}>
                    <PageServicesField
                        services={services}
                        selected={data.services}
                        errors={errors as Partial<Record<string, string>>}
                        onChange={(selected) => form.setData('services', selected)}
                    />
                </Section>
            )}

            <Section title={t('statusPages.form.monitors')} description={t('statusPages.form.monitorsHint')}>
                {monitors.length === 0 ? (
                    <p className="text-sm text-muted-foreground">{t('statusPages.form.noMonitors')}</p>
                ) : (
                    <MonitorChecklist
                        monitors={monitors}
                        selected={data.monitor_ids}
                        onChange={(ids) => form.setData('monitor_ids', ids)}
                    />
                )}
                {placed.length > 1 && (
                    <div className="grid min-w-0 grid-cols-1 gap-2">
                        <div className="grid gap-1">
                            <Label>{t('statusPages.form.order')}</Label>
                            <p className="text-sm text-muted-foreground">{t('statusPages.form.orderHint')}</p>
                        </div>
                        <WindowedList
                            items={placed}
                            rowHeight={PLACED_HEIGHT}
                            className="rounded-lg border bg-background"
                            rowsClassName="divide-y"
                        >
                            {({ monitor, index }) => (
                                <div
                                    role="listitem"
                                    key={monitor.id}
                                    className="flex items-center gap-3 py-1.5 pr-1.5 pl-3"
                                >
                                    <span className="w-5 font-mono text-xs text-subtle tabular-nums">{index + 1}</span>
                                    <span className="truncate text-sm font-medium">{monitor.name}</span>
                                    {monitor.group && (
                                        <span className="truncate text-xs text-subtle">{monitor.group}</span>
                                    )}
                                    <span className="ml-auto flex shrink-0">
                                        <WithTooltip label={t('statusPages.form.up')}>
                                            <Button
                                                type="button"
                                                variant="ghost"
                                                size="icon-sm"
                                                disabled={index === 0}
                                                aria-label={t('statusPages.form.moveUp', { name: monitor.name })}
                                                onClick={() => move(index, -1)}
                                            >
                                                <ArrowUp />
                                            </Button>
                                        </WithTooltip>
                                        <WithTooltip label={t('statusPages.form.down')}>
                                            <Button
                                                type="button"
                                                variant="ghost"
                                                size="icon-sm"
                                                disabled={index === placed.length - 1}
                                                aria-label={t('statusPages.form.moveDown', { name: monitor.name })}
                                                onClick={() => move(index, 1)}
                                            >
                                                <ArrowDown />
                                            </Button>
                                        </WithTooltip>
                                    </span>
                                </div>
                            )}
                        </WindowedList>
                    </div>
                )}
            </Section>

            <Section title={t('statusPages.form.appearance')} description={t('statusPages.form.appearanceHint')}>
                <Field
                    name="logo_url"
                    type="url"
                    label={t('statusPages.form.logo')}
                    hint={t('statusPages.form.logoHint')}
                    placeholder="https://example.com/logo.svg"
                    value={data.logo_url ?? ''}
                    error={errors.logo_url}
                    onChange={(event) => form.setData('logo_url', event.target.value)}
                    className="font-mono"
                />
                <div className="grid gap-2">
                    <Label>{t('statusPages.form.theme')}</Label>
                    <div>
                        <Segmented<PageTheme>
                            label={t('statusPages.form.theme')}
                            value={data.theme}
                            options={themes.map((value) => ({ value, label: t(`statusPages.form.themes.${value}`) }))}
                            onChange={(theme) => form.setData('theme', theme)}
                        />
                    </div>
                    {errors.theme && <p className="text-sm text-destructive">{errors.theme}</p>}
                </div>
                <TextAreaField
                    name="footer_text"
                    label={t('statusPages.form.footer')}
                    hint={t('statusPages.form.footerHint')}
                    value={data.footer_text ?? ''}
                    error={errors.footer_text}
                    onChange={(event) => form.setData('footer_text', event.target.value)}
                />
            </Section>

            <Section
                title={t('statusPages.subscriptions.title')}
                description={t('statusPages.subscriptions.description')}
            >
                <SubscriptionsField
                    enabled={data.subscriptions_enabled}
                    outageMails={data.outage_mails_enabled}
                    mailConfigured={mailConfigured}
                    error={errors.subscriptions_enabled}
                    onEnabledChange={(enabled) => form.setData('subscriptions_enabled', enabled)}
                    onOutageMailsChange={(outageMails) => form.setData('outage_mails_enabled', outageMails)}
                />
            </Section>

            <Section title={t('statusPages.domain.title')} description={t('statusPages.domain.description')}>
                <Field
                    name="custom_domain"
                    label={t('statusPages.domain.label')}
                    placeholder={t('statusPages.domain.placeholder')}
                    hint={t('statusPages.domain.hint')}
                    value={data.custom_domain ?? ''}
                    error={errors.custom_domain}
                    onChange={(event) => form.setData('custom_domain', event.target.value)}
                    autoCapitalize="none"
                    spellCheck={false}
                    className="font-mono"
                />
                {domain && (
                    <div className="grid gap-3 rounded-lg border bg-background p-4 text-sm">
                        <p>
                            {t('statusPages.domain.address')}{' '}
                            <span className="font-mono font-medium break-all">https://{domain}</span>
                        </p>
                        <div className="grid gap-1.5 text-muted-foreground">
                            <p className="font-medium text-foreground">{t('statusPages.domain.setupTitle')}</p>
                            <p>{t('statusPages.domain.dns', { host: appHost })}</p>
                            <p>{t('statusPages.domain.tls')}</p>
                            <p>{t('statusPages.domain.fallback', { path: `/status/${data.slug}` })}</p>
                        </div>
                    </div>
                )}
            </Section>

            <div className="flex items-center justify-end gap-2">
                <Button variant="ghost" asChild>
                    <Link href="/status-pages">{t('statusPages.cancel')}</Link>
                </Button>
                <Button type="submit" disabled={form.processing}>
                    {submitLabel}
                </Button>
            </div>
        </form>
    );
}

function slugify(text: string): string {
    return text
        .toLowerCase()
        .normalize('NFKD')
        .replace(/[^a-z0-9]+/g, '-')
        .replace(/^-+|-+$/g, '');
}
