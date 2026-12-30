import { Link, router, useForm } from '@inertiajs/react';
import type { FormEvent, ReactNode } from 'react';

import { AnnouncementText, emailsHint, Extra, type AnnouncementWords } from '@/components/announcement-text';
import { DraftBadge } from '@/components/page-checklist';
import { Section } from '@/components/section';
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
    AlertDialogTrigger,
} from '@/components/ui/alert-dialog';
import { Button } from '@/components/ui/button';
import { WindowedList } from '@/components/windowed-list';
import { AppLayout } from '@/layouts/app-layout';
import { FormPage } from '@/layouts/form-page';
import { keepErrorsInView } from '@/lib/form';
import { formatRelative } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { AnnouncementCopy, SharedAnnouncement } from '@/types/announcements';

/** What a page measures in the list, until it has been drawn. */
const ROW_HEIGHT = 53;

interface Props {
    announcement: SharedAnnouncement;
    copies: AnnouncementCopy[];
}

export default function Show({ announcement, copies }: Props) {
    const url = `/announcements/${announcement.id}`;
    const open = copies.filter((copy) => !copy.resolved_at).length;
    const canReopen = copies.some((copy) => copy.resolved_at && copy.resolved_at === announcement.resolved_at);
    const gone = announcement.pages - copies.length;
    // Among hundreds of pages the ones that went their own way are what someone looks for.
    const wentAlone = (copy: AnnouncementCopy) => copy.own !== null || copy.resolved_at !== announcement.resolved_at;
    const listed = [...copies.filter(wentAlone), ...copies.filter((copy) => !wentAlone(copy))];

    return (
        <FormPage title={announcement.title} back={{ href: '/announcements', label: t('statusPages.shared.back') }}>
            <div className="grid gap-6">
                <section className="grid gap-3 rounded-xl border bg-card p-5">
                    <div className="flex flex-wrap items-center justify-between gap-3">
                        <div className="grid gap-0.5">
                            <p className="text-sm font-semibold">
                                {open === 0
                                    ? t('statusPages.shared.list.resolved')
                                    : open === 1
                                      ? t('statusPages.shared.show.open.one')
                                      : t('statusPages.shared.show.open.other', { count: open })}
                            </p>
                            <p className="text-xs text-subtle">
                                {t('statusPages.shared.show.posted', {
                                    time: formatRelative(announcement.created_at),
                                })}
                            </p>
                        </div>
                        <div className="flex flex-wrap items-center gap-2">
                            <DeleteEverywhere url={url} name={announcement.title} />
                            {canReopen && (
                                <Button
                                    type="button"
                                    variant="outline"
                                    onClick={() => router.delete(`${url}/resolution`, { preserveScroll: true })}
                                >
                                    {t('statusPages.shared.show.reopen')}
                                </Button>
                            )}
                            {open > 0 && (
                                <Button
                                    type="button"
                                    onClick={() => router.post(`${url}/resolution`, {}, { preserveScroll: true })}
                                >
                                    {t('statusPages.shared.show.resolve')}
                                </Button>
                            )}
                        </div>
                    </div>
                    {open > 0 && (
                        <p className="text-xs text-muted-foreground">{t('statusPages.shared.show.resolveHint')}</p>
                    )}
                    {canReopen && (
                        <p className="text-xs text-muted-foreground">{t('statusPages.shared.show.reopenHint')}</p>
                    )}
                </section>

                {copies.length > 0 && (
                    <EditEverywhere
                        // Saved text comes back from the server, trimmed and all.
                        key={JSON.stringify([announcement.title, announcement.body, announcement.level])}
                        url={url}
                        announcement={announcement}
                        copies={copies}
                    />
                )}

                <Section
                    title={t('statusPages.shared.show.pages')}
                    description={t('statusPages.shared.show.pagesHint')}
                >
                    {copies.length > 0 && (
                        <WindowedList
                            items={listed}
                            rowHeight={ROW_HEIGHT}
                            className="rounded-lg border"
                            rowsClassName="divide-y"
                        >
                            {(copy) => <Copy key={copy.id} copy={copy} together={announcement.resolved_at} />}
                        </WindowedList>
                    )}
                    {gone > 0 && (
                        <p className="text-xs text-muted-foreground">
                            {gone === 1
                                ? t('statusPages.shared.show.gone.one')
                                : t('statusPages.shared.show.gone.other', { count: gone })}
                        </p>
                    )}
                </Section>
            </div>
        </FormPage>
    );
}

Show.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function EditEverywhere({
    url,
    announcement,
    copies,
}: {
    url: string;
    announcement: SharedAnnouncement;
    copies: AnnouncementCopy[];
}) {
    const own = copies.filter((copy) => copy.own);
    const form = useForm<AnnouncementWords & { notify_subscribers: boolean; overwrite: boolean }>({
        title: announcement.title,
        body: announcement.body ?? '',
        level: announcement.level,
        notify_subscribers: false,
        overwrite: false,
    });
    const errors = form.errors as Record<string, string | undefined>;
    const changed = copies.filter((copy) => !copy.own || form.data.overwrite);
    const emails = changed.filter((copy) => !copy.resolved_at).reduce((sum, copy) => sum + copy.readers, 0);

    // The server refuses when one of these changed after it was shown here.
    form.transform((data) => ({
        ...data,
        overwrite: data.overwrite ? own.map(({ id, updated_at }) => ({ id, updated_at })) : [],
    }));

    function submit(event: FormEvent) {
        event.preventDefault();
        form.put(url, {
            ...keepErrorsInView,
            preserveScroll: true,
            onError: (rejected) => {
                keepErrorsInView.onError();

                // What the pages say is new by now, so replacing it takes another look.
                if ('overwrite' in rejected) {
                    form.setData('overwrite', false);
                }
            },
        });
    }

    return (
        <form onSubmit={submit}>
            <Section title={t('statusPages.shared.show.edit')} description={t('statusPages.shared.show.editHint')}>
                <AnnouncementText
                    value={form.data}
                    errors={form.errors}
                    onChange={(change) => form.setData((data) => ({ ...data, ...change }))}
                />
                {own.length > 0 && (
                    <Extra
                        label={
                            own.length === 1
                                ? t('statusPages.shared.show.overwrite.one')
                                : t('statusPages.shared.show.overwrite.other', { count: own.length })
                        }
                        hint={own.map((copy) => copy.page.name).join(', ')}
                        checked={form.data.overwrite}
                        onChange={(checked) => form.setData('overwrite', checked)}
                    />
                )}
                {errors.overwrite && (
                    <p role="alert" className="text-sm text-destructive">
                        {errors.overwrite}
                    </p>
                )}
                {emails > 0 && (
                    <Extra
                        label={t('statusPages.shared.notify.label')}
                        hint={emailsHint(emails)}
                        checked={form.data.notify_subscribers}
                        onChange={(checked) => form.setData('notify_subscribers', checked)}
                    />
                )}
                <div className="flex justify-end">
                    <Button type="submit" disabled={form.processing || changed.length === 0}>
                        {changed.length === 1
                            ? t('statusPages.shared.show.save.one')
                            : t('statusPages.shared.show.save.other', { count: changed.length })}
                    </Button>
                </div>
            </Section>
        </form>
    );
}

function Copy({
    copy: { page, resolved_at, own },
    together,
}: {
    copy: AnnouncementCopy;
    /** When it was resolved on all pages together. */
    together: string | null;
}) {
    const isAlone = resolved_at !== together;
    const time = resolved_at ? formatRelative(resolved_at) : '';
    const state = resolved_at
        ? t(isAlone ? 'statusPages.shared.show.state.resolvedAlone' : 'statusPages.shared.show.state.resolved', {
              time,
          })
        : t(isAlone ? 'statusPages.shared.show.state.openAlone' : 'statusPages.shared.show.state.open');

    return (
        <div role="listitem" className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1 px-4 py-3">
            <div className="grid min-w-0 gap-0.5">
                <div className="flex min-w-0 items-center gap-2">
                    <Link
                        href={`/status-pages/${page.id}/edit`}
                        className="truncate text-sm font-medium underline-offset-4 outline-none hover:underline focus-visible:underline"
                    >
                        {page.name}
                    </Link>
                    {!page.published && <DraftBadge />}
                    {own && (
                        <span className="shrink-0 rounded-full border border-status-degraded/40 px-1.5 text-[11px] text-status-degraded">
                            {t('statusPages.shared.show.own')}
                        </span>
                    )}
                </div>
                {own && (
                    <div className="grid gap-0.5 text-xs wrap-break-word text-muted-foreground">
                        <p>{own.title}</p>
                        {own.body && <p className="whitespace-pre-line text-subtle">{own.body}</p>}
                    </div>
                )}
            </div>
            <span className={cn('text-xs', isAlone ? 'text-status-degraded' : 'text-muted-foreground')}>{state}</span>
        </div>
    );
}

function DeleteEverywhere({ url, name }: { url: string; name: string }) {
    return (
        <AlertDialog>
            <AlertDialogTrigger asChild>
                <Button type="button" variant="ghost" className="text-destructive">
                    {t('statusPages.shared.show.delete')}
                </Button>
            </AlertDialogTrigger>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>{t('statusPages.shared.show.confirmTitle', { name })}</AlertDialogTitle>
                    <AlertDialogDescription>{t('statusPages.shared.show.confirmDescription')}</AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>{t('statusPages.shared.show.cancel')}</AlertDialogCancel>
                    <AlertDialogAction onClick={() => router.delete(url)}>
                        {t('statusPages.shared.show.confirm')}
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
