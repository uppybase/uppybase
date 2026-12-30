import { Link, router, useForm } from '@inertiajs/react';
import { CircleAlert, Info, TriangleAlert, type LucideIcon } from 'lucide-react';
import { useState, type FormEvent } from 'react';

import { Field } from '@/components/field';
import { NotifySubscribers } from '@/components/notify-subscribers';
import { Section } from '@/components/section';
import { Segmented } from '@/components/segmented';
import { TextAreaField } from '@/components/text-area-field';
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
import { Label } from '@/components/ui/label';
import { formatRelative } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { Announcement, AnnouncementLevel } from '@/types';

export const announcementLevels: Record<AnnouncementLevel, { icon: LucideIcon; className: string }> = {
    info: { icon: Info, className: 'text-brand' },
    warning: { icon: TriangleAlert, className: 'text-status-degraded' },
    critical: { icon: CircleAlert, className: 'text-status-down' },
};

export const levelOptions = (['info', 'warning', 'critical'] as const).map((value) => ({
    value,
    label: t(`statusPages.announcements.levels.${value}`),
}));

interface Props {
    pageId: string;
    announcements: Announcement[];
    /** How many people an email about an announcement would reach. */
    reach: number;
}

/** What the team tells visitors of one status page, managed next to the page's own settings. */
export function Announcements({ pageId, announcements, reach }: Props) {
    const [editing, setEditing] = useState<string | null>(null);
    const url = `/status-pages/${pageId}/announcements`;

    function resolve(announcement: Announcement, resolved: boolean) {
        router.put(
            `${url}/${announcement.id}`,
            { title: announcement.title, body: announcement.body, resolved },
            { preserveScroll: true },
        );
    }

    return (
        <Section title={t('statusPages.announcements.title')} description={t('statusPages.announcements.description')}>
            {announcements.length === 0 ? (
                <p className="text-sm text-muted-foreground">{t('statusPages.announcements.empty')}</p>
            ) : (
                <ul className="divide-y rounded-lg border">
                    {announcements.map((announcement) => {
                        const level = announcementLevels[announcement.level];
                        const Icon = level.icon;

                        if (editing === announcement.id) {
                            return (
                                <li key={announcement.id} className="p-4">
                                    <AnnouncementForm
                                        url={`${url}/${announcement.id}`}
                                        announcement={announcement}
                                        reach={announcement.resolved_at ? 0 : reach}
                                        onDone={() => setEditing(null)}
                                    />
                                </li>
                            );
                        }

                        return (
                            <li
                                key={announcement.id}
                                className={cn(
                                    'flex flex-wrap items-start gap-x-3 gap-y-2 p-4',
                                    announcement.resolved_at && 'opacity-60',
                                )}
                            >
                                <Icon className={cn('mt-0.5 size-4 shrink-0', level.className)} />
                                <div className="grid min-w-0 flex-1 basis-48 gap-1">
                                    <p className="text-sm font-medium">{announcement.title}</p>
                                    {announcement.body && (
                                        <p className="text-sm whitespace-pre-line text-muted-foreground">
                                            {announcement.body}
                                        </p>
                                    )}
                                    <p className="text-xs text-subtle">
                                        {announcement.resolved_at
                                            ? t('statusPages.announcements.resolved', {
                                                  time: formatRelative(announcement.resolved_at),
                                              })
                                            : t('statusPages.announcements.posted', {
                                                  time: formatRelative(announcement.created_at),
                                              })}
                                    </p>
                                </div>
                                <div className="flex items-center gap-1">
                                    <Button
                                        type="button"
                                        variant="outline"
                                        size="sm"
                                        onClick={() => resolve(announcement, !announcement.resolved_at)}
                                    >
                                        {t(
                                            announcement.resolved_at
                                                ? 'statusPages.announcements.reopen'
                                                : 'statusPages.announcements.resolve',
                                        )}
                                    </Button>
                                    <Button
                                        type="button"
                                        variant="ghost"
                                        size="sm"
                                        onClick={() => setEditing(announcement.id)}
                                    >
                                        {t('statusPages.announcements.edit')}
                                    </Button>
                                    <DeleteAnnouncement url={`${url}/${announcement.id}`} name={announcement.title} />
                                </div>
                                {announcement.shared_announcement_id && (
                                    <p className="basis-full pl-7 text-xs text-muted-foreground">
                                        <Link
                                            href={`/announcements/${announcement.shared_announcement_id}`}
                                            className="font-medium text-brand underline-offset-4 outline-none hover:underline focus-visible:underline"
                                        >
                                            {t('statusPages.announcements.shared')}
                                        </Link>
                                        {'. '}
                                        {t('statusPages.announcements.sharedHint')}
                                    </p>
                                )}
                            </li>
                        );
                    })}
                </ul>
            )}

            <div className="grid gap-3 rounded-lg border bg-background p-4">
                <h3 className="text-sm font-medium">{t('statusPages.announcements.new')}</h3>
                <AnnouncementForm url={url} reach={reach} />
            </div>
        </Section>
    );
}

interface FormData {
    title: string;
    body: string;
    level: AnnouncementLevel;
    notify_subscribers: boolean;
}

function AnnouncementForm({
    url,
    announcement,
    reach,
    onDone,
}: {
    url: string;
    reach: number;
    announcement?: Announcement;
    onDone?: () => void;
}) {
    const form = useForm<FormData>({
        title: announcement?.title ?? '',
        body: announcement?.body ?? '',
        level: announcement?.level ?? 'info',
        notify_subscribers: false,
    });
    const { data, errors } = form;
    // Both forms can be on the page at once, so their fields need ids of their own...
    const id = announcement?.id ?? 'new';

    function submit(event: FormEvent) {
        event.preventDefault();

        if (announcement) {
            form.put(url, { preserveScroll: true, onSuccess: onDone });
        } else {
            form.post(url, { preserveScroll: true, onSuccess: () => form.reset() });
        }
    }

    return (
        <form onSubmit={submit} className="grid gap-4">
            <Field
                name={`announcement-title-${id}`}
                label={t('statusPages.announcements.titleLabel')}
                placeholder={t('statusPages.announcements.titlePlaceholder')}
                value={data.title}
                error={errors.title}
                onChange={(event) => form.setData('title', event.target.value)}
            />
            <TextAreaField
                name={`announcement-body-${id}`}
                label={t('statusPages.announcements.body')}
                hint={t('statusPages.announcements.bodyHint')}
                value={data.body}
                error={errors.body}
                rows={3}
                onChange={(event) => form.setData('body', event.target.value)}
            />
            {reach > 0 && (
                <NotifySubscribers
                    count={reach}
                    checked={data.notify_subscribers}
                    onChange={(checked) => form.setData('notify_subscribers', checked)}
                />
            )}
            <div className="flex flex-wrap items-end justify-between gap-3">
                <div className="grid gap-2">
                    <Label>{t('statusPages.announcements.level')}</Label>
                    <Segmented<AnnouncementLevel>
                        label={t('statusPages.announcements.level')}
                        value={data.level}
                        options={levelOptions}
                        onChange={(level) => form.setData('level', level)}
                    />
                </div>
                <div className="flex items-center gap-2">
                    {onDone && (
                        <Button type="button" variant="ghost" onClick={onDone}>
                            {t('statusPages.cancel')}
                        </Button>
                    )}
                    <Button type="submit" variant={announcement ? 'default' : 'outline'} disabled={form.processing}>
                        {t(announcement ? 'statusPages.announcements.save' : 'statusPages.announcements.post')}
                    </Button>
                </div>
            </div>
        </form>
    );
}

function DeleteAnnouncement({ url, name }: { url: string; name: string }) {
    return (
        <AlertDialog>
            <AlertDialogTrigger asChild>
                <Button type="button" variant="ghost" size="sm" className="text-destructive">
                    {t('statusPages.announcements.delete')}
                </Button>
            </AlertDialogTrigger>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>{t('statusPages.announcements.confirmTitle', { name })}</AlertDialogTitle>
                    <AlertDialogDescription>{t('statusPages.announcements.confirmDescription')}</AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>{t('statusPages.cancel')}</AlertDialogCancel>
                    <AlertDialogAction onClick={() => router.delete(url, { preserveScroll: true })}>
                        {t('statusPages.announcements.confirm')}
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}
