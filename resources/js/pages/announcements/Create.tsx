import { useForm } from '@inertiajs/react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { AnnouncementText, emailsHint, Extra, type AnnouncementWords } from '@/components/announcement-text';
import { LabelChoices, toSelector } from '@/components/maintenance-coverage';
import { PageChecklist } from '@/components/page-checklist';
import { Section } from '@/components/section';
import { Segmented } from '@/components/segmented';
import { Button } from '@/components/ui/button';
import { useAnnouncementPreview } from '@/hooks/use-announcement-preview';
import { AppLayout } from '@/layouts/app-layout';
import { FormPage } from '@/layouts/form-page';
import { keepErrorsInView } from '@/lib/form';
import { t } from '@/lib/i18n';
import type { AnnouncementPreview, PageOption } from '@/types/announcements';
import type { LabelKind, LabelOptions, MaintenanceSelector, SelectorChoices } from '@/types/maintenance';

type Way = 'chosen' | 'published' | 'labels';

interface Props {
    pages: PageOption[];
    labels: LabelOptions;
    /** The pages to start with. */
    chosen: string[];
    /** What it was opened for, when no page shows that. */
    missed: 'monitors' | 'outage' | null;
    /** The labels to start with. */
    selector: MaintenanceSelector | null;
}

export default function Create({ pages, labels, chosen, missed, selector }: Props) {
    const [way, setWay] = useState<Way>(selector ? 'labels' : 'chosen');
    const [pageIds, setPageIds] = useState(chosen);
    const [choices, setChoices] = useState<SelectorChoices>(() => choicesOf(selector));
    const form = useForm<AnnouncementWords & { notify_subscribers: boolean }>({
        title: '',
        body: '',
        level: 'info',
        notify_subscribers: false,
    });
    const errors = form.errors as Record<string, string | undefined>;
    const where =
        way === 'published'
            ? { all_published: true }
            : way === 'labels'
              ? { selector: toSelector(choices) }
              : { page_ids: pageIds };
    const { preview, hasFailed, refresh } = useAnnouncementPreview(where);
    const count = preview ? preview.pages.length + preview.unpublished.length : 0;

    // The server refuses when these are no longer the pages, so nothing goes where nobody meant it to.
    form.transform((words) => ({
        ...words,
        notify_subscribers: words.notify_subscribers && (preview?.emails ?? 0) > 0,
        pages: where,
        shown: {
            pages: preview?.pages.map((page) => page.id) ?? [],
            unpublished: preview?.unpublished.map((page) => page.id) ?? [],
        },
    }));

    function submit(event: FormEvent) {
        event.preventDefault();

        if (count > 0) {
            form.post('/announcements', {
                ...keepErrorsInView,
                onError: () => {
                    keepErrorsInView.onError();
                    refresh();
                },
            });
        }
    }

    return (
        <FormPage
            title={t('statusPages.shared.new')}
            back={{ href: '/announcements', label: t('statusPages.shared.back') }}
        >
            <form onSubmit={submit} className="grid gap-6">
                <Section title={t('statusPages.shared.form.what')} description={t('statusPages.shared.description')}>
                    <AnnouncementText
                        value={form.data}
                        errors={errors}
                        onChange={(change) => form.setData((data) => ({ ...data, ...change }))}
                    />
                </Section>

                <Section title={t('statusPages.shared.form.where')}>
                    {missed && (
                        <p className="rounded-lg border border-status-degraded/40 px-4 py-3 text-sm">
                            {t(`statusPages.shared.form.missed.${missed}`)}
                        </p>
                    )}
                    <div>
                        <Segmented<Way>
                            label={t('statusPages.shared.form.by')}
                            value={way}
                            options={(['chosen', 'published', 'labels'] as const).map((value) => ({
                                value,
                                label: t(`statusPages.shared.form.ways.${value}`),
                            }))}
                            onChange={setWay}
                        />
                    </div>
                    {way === 'chosen' &&
                        (pages.length === 0 ? (
                            <p className="text-sm text-muted-foreground">{t('statusPages.shared.form.noPages')}</p>
                        ) : (
                            <PageChecklist pages={pages} selected={pageIds} onChange={setPageIds} />
                        ))}
                    {way === 'labels' && (
                        <>
                            <p className="text-sm text-muted-foreground">{t('statusPages.shared.form.labelsHint')}</p>
                            <LabelChoices
                                labels={labels}
                                choices={choices}
                                saved={null}
                                errors={errors}
                                onChange={setChoices}
                            />
                        </>
                    )}

                    <div aria-live="polite" className="grid gap-3 rounded-lg border bg-background p-4 text-sm">
                        {hasFailed ? (
                            <p className="flex flex-wrap items-center gap-2 text-destructive">
                                {t('statusPages.shared.form.failed')}
                                <Button type="button" variant="outline" size="sm" onClick={refresh}>
                                    {t('statusPages.shared.form.retry')}
                                </Button>
                            </p>
                        ) : preview === null ? (
                            <p className="text-muted-foreground">{t('statusPages.shared.form.looking')}</p>
                        ) : count === 0 ? (
                            <p className="text-muted-foreground">
                                {t(
                                    way === 'labels' && Object.values(choices).some((names) => names.length > 0)
                                        ? 'statusPages.shared.form.noneMatch'
                                        : 'statusPages.shared.form.none',
                                )}
                            </p>
                        ) : (
                            <Destinations preview={preview} />
                        )}
                    </div>
                    {errors.pages && (
                        <p role="alert" className="text-sm text-destructive">
                            {errors.pages}
                        </p>
                    )}
                </Section>

                {preview !== null && count > 0 && (
                    <Section title={t('statusPages.shared.form.who')}>
                        {preview.emails > 0 ? (
                            <Extra
                                label={t('statusPages.shared.notify.label')}
                                hint={emailsHint(preview.emails, preview.people)}
                                checked={form.data.notify_subscribers}
                                onChange={(checked) => form.setData('notify_subscribers', checked)}
                            />
                        ) : (
                            <p className="text-sm text-muted-foreground">{t('statusPages.shared.form.noReaders')}</p>
                        )}
                    </Section>
                )}

                <div className="flex justify-end">
                    <Button type="submit" disabled={form.processing || count === 0}>
                        {count === 0
                            ? t('statusPages.shared.form.post.none')
                            : count === 1
                              ? t('statusPages.shared.form.post.one')
                              : t('statusPages.shared.form.post.other', { count })}
                    </Button>
                </div>
            </form>
        </FormPage>
    );
}

Create.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function Destinations({ preview: { pages, unpublished } }: { preview: AnnouncementPreview }) {
    return (
        <>
            {pages.length > 0 && (
                <Names
                    title={
                        pages.length === 1
                            ? t('statusPages.shared.form.on.one')
                            : t('statusPages.shared.form.on.other', { count: pages.length })
                    }
                    pages={pages}
                />
            )}
            {unpublished.length > 0 && (
                <Names
                    title={
                        unpublished.length === 1
                            ? t('statusPages.shared.form.unpublished.one')
                            : t('statusPages.shared.form.unpublished.other', { count: unpublished.length })
                    }
                    pages={unpublished}
                />
            )}
        </>
    );
}

function Names({ title, pages }: { title: string; pages: { id: string; name: string }[] }) {
    return (
        <div className="grid gap-1">
            <p className="font-medium">{title}</p>
            <p className="max-h-40 overflow-y-auto wrap-break-word text-muted-foreground">
                {pages.map((page) => page.name).join(', ')}
            </p>
        </div>
    );
}

function choicesOf(selector: MaintenanceSelector | null): SelectorChoices {
    const names = (kind: LabelKind) =>
        (selector?.[kind] ?? []).map((label) => (kind === 'services' ? label.id : label.name));

    return {
        tags: names('tags'),
        groups: names('groups'),
        environments: names('environments'),
        services: names('services'),
    };
}
