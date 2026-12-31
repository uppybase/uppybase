import { Head, Link } from '@inertiajs/react';
import { ChevronLeft, Megaphone, Plus } from 'lucide-react';
import type { ReactNode } from 'react';

import { announcementLevels } from '@/components/announcements';
import { EmptyState } from '@/components/empty-state';
import { inPlace } from '@/components/monitor-filters';
import { Button } from '@/components/ui/button';
import { AppLayout } from '@/layouts/app-layout';
import { formatRelative } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { SharedAnnouncementSummary } from '@/types/announcements';

interface Props {
    announcements: {
        data: SharedAnnouncementSummary[];
        next_page_url: string | null;
        prev_page_url: string | null;
    };
}

export default function Index({ announcements }: Props) {
    const { data, next_page_url, prev_page_url } = announcements;
    const create = (
        <Button asChild size="sm">
            <Link href="/announcements/create">
                <Plus /> {t('statusPages.shared.new')}
            </Link>
        </Button>
    );

    return (
        <>
            <Head title={t('statusPages.shared.title')} />

            <Link
                href="/status-pages"
                className="inline-flex items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
            >
                <ChevronLeft className="size-4" /> {t('statusPages.back')}
            </Link>
            <div className="mt-2 flex flex-wrap items-start justify-between gap-4">
                <div>
                    <h1 className="text-2xl font-semibold tracking-tight">{t('statusPages.shared.title')}</h1>
                    <p className="mt-1 max-w-2xl text-sm text-muted-foreground">
                        {t('statusPages.shared.description')}
                    </p>
                </div>
                {data.length > 0 && create}
            </div>

            {data.length === 0 ? (
                <EmptyState
                    className="mt-6"
                    icon={Megaphone}
                    title={t('statusPages.shared.empty.title')}
                    description={t('statusPages.shared.empty.description')}
                >
                    {create}
                </EmptyState>
            ) : (
                <ul className="mt-6 divide-y rounded-xl border bg-card">
                    {data.map((announcement) => (
                        <Row key={announcement.id} announcement={announcement} />
                    ))}
                </ul>
            )}

            {(prev_page_url || next_page_url) && (
                <nav className="mt-2 flex items-center justify-between px-1 text-xs">
                    <PageLink href={prev_page_url}>{t('logs.pagination.newer')}</PageLink>
                    <PageLink href={next_page_url}>{t('logs.pagination.older')}</PageLink>
                </nav>
            )}
        </>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function Row({ announcement: { id, title, level, created_at, tally } }: { announcement: SharedAnnouncementSummary }) {
    const { icon: Icon, className } = announcementLevels[level];

    return (
        <li className={cn('relative flex items-start gap-3 px-5 py-4', tally.open === 0 && 'opacity-60')}>
            <Icon className={cn('mt-0.5 size-4 shrink-0', className)} aria-hidden="true" />
            <div className="grid min-w-0 gap-0.5">
                <Link
                    href={`/announcements/${id}`}
                    className="font-medium wrap-break-word outline-none after:absolute after:inset-0 hover:underline focus-visible:underline"
                >
                    {title}
                </Link>
                <p className="flex flex-wrap gap-x-3 text-xs text-muted-foreground">
                    <span>
                        {tally.open === 0
                            ? t('statusPages.shared.list.resolved')
                            : tally.open === 1
                              ? t('statusPages.shared.list.open.one')
                              : t('statusPages.shared.list.open.other', { count: tally.open })}
                    </span>
                    {tally.own_text > 0 && (
                        <span>
                            {tally.own_text === 1
                                ? t('statusPages.shared.list.own.one')
                                : t('statusPages.shared.list.own.other', { count: tally.own_text })}
                        </span>
                    )}
                    <span className="text-subtle">
                        {t('statusPages.shared.show.posted', { time: formatRelative(created_at) })}
                    </span>
                </p>
            </div>
        </li>
    );
}

function PageLink({ href, children }: { href: string | null; children: ReactNode }) {
    if (!href) {
        return <span className="text-subtle/60">{children}</span>;
    }

    return (
        <Link
            {...inPlace}
            href={href}
            className="font-medium text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:underline"
        >
            {children}
        </Link>
    );
}
