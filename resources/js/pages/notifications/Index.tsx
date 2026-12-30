import { ManagedByBadge } from '@/components/managed-by';
import { WithTooltip } from '@/components/ui/tooltip';
import { EmptyState } from '@/components/empty-state';
import { Head, Link, router } from '@inertiajs/react';
import { BellRing, Plus } from 'lucide-react';
import type { ReactNode } from 'react';

import { channelIcons } from '@/components/channel-icon';
import { NoMatch } from '@/components/no-match';
import { SearchInput } from '@/components/search-input';
import { AlertingTabs } from '@/components/alerting-tabs';
import { Button } from '@/components/ui/button';
import { WindowedList } from '@/components/windowed-list';
import { useUrlFilters } from '@/hooks/use-url-filters';
import { AppLayout } from '@/layouts/app-layout';
import { t } from '@/lib/i18n';
import { matchesWords } from '@/lib/search';
import type { Channel } from '@/types';

/** A list this short is in view at once, and a search field only clutter. */
const SEARCH_FROM = 5;
/** What a channel measures in the list, until it has been drawn. */
const ROW_HEIGHT = 69;

export default function Index({ channels }: { channels: Channel[] }) {
    const { filters, set, clear } = useUrlFilters(['search']);
    const shown = channels.filter((channel) =>
        matchesWords(filters.search, [channel.name, t(`notifications.kind.${channel.kind}`)]),
    );

    return (
        <>
            <Head title={t('notifications.title')} />
            <AlertingTabs />

            <div className="flex flex-wrap items-start justify-between gap-4">
                <div>
                    <h1 className="text-2xl font-semibold tracking-tight">{t('notifications.title')}</h1>
                    <p className="mt-1 text-sm text-muted-foreground">{t('notifications.description')}</p>
                </div>
                <Button asChild size="sm">
                    <Link href="/notifications/create">
                        <Plus /> {t('notifications.new')}
                    </Link>
                </Button>
            </div>

            {channels.length > SEARCH_FROM && (
                <div role="search" className="mt-4">
                    <SearchInput
                        label={t('notifications.search')}
                        value={filters.search}
                        onChange={(term) => set('search', term)}
                    />
                </div>
            )}

            {channels.length === 0 ? (
                <EmptyState
                    className="mt-6"
                    icon={BellRing}
                    title={t('notifications.empty.title')}
                    description={t('notifications.empty.description')}
                >
                    <Button asChild size="sm" variant="outline">
                        <Link href="/notifications/create">
                            <Plus /> {t('notifications.new')}
                        </Link>
                    </Button>
                </EmptyState>
            ) : shown.length === 0 ? (
                <NoMatch
                    className="mt-6"
                    text={t('notifications.noMatch')}
                    action={t('notifications.showAll')}
                    onClear={clear}
                />
            ) : (
                <WindowedList
                    items={shown}
                    rowHeight={ROW_HEIGHT}
                    className="mt-6 rounded-xl border bg-card"
                    rowsClassName="divide-y"
                >
                    {(channel) => {
                        const Icon = channelIcons[channel.kind];

                        return (
                            <div
                                role="listitem"
                                key={channel.id}
                                className="flex flex-wrap items-center gap-4 px-5 py-4"
                            >
                                <span className="flex size-9 items-center justify-center rounded-lg bg-surface-raised text-muted-foreground">
                                    <Icon className="size-4" />
                                </span>
                                <div className="min-w-0 flex-1 basis-48">
                                    <div className="flex items-center gap-2">
                                        <span className="truncate font-medium">{channel.name}</span>
                                        <ManagedByBadge managedBy={channel.managed_by} iconOnly />
                                        {!channel.enabled && (
                                            <span className="rounded-full border px-1.5 text-[11px] text-muted-foreground">
                                                {t('notifications.disabled')}
                                            </span>
                                        )}
                                        {channel.rate_limit === null && (
                                            <WithTooltip label={t('notifications.noLimitHint')}>
                                                <span className="rounded-full bg-status-degraded/15 px-1.5 text-[11px] font-medium text-status-degraded">
                                                    {t('notifications.noLimit')}
                                                </span>
                                            </WithTooltip>
                                        )}
                                        {channel.needs_backup && (
                                            <WithTooltip label={t('notifications.needsBackupHint')}>
                                                <span className="rounded-full bg-status-degraded/15 px-1.5 text-[11px] font-medium text-status-degraded">
                                                    {t('notifications.needsBackup')}
                                                </span>
                                            </WithTooltip>
                                        )}
                                    </div>
                                    <div className="font-mono text-xs text-muted-foreground">
                                        {t(`notifications.kind.${channel.kind}`)}
                                    </div>
                                </div>
                                <Button
                                    variant="outline"
                                    size="sm"
                                    onClick={() =>
                                        router.post(`/notifications/${channel.id}/test`, {}, { preserveScroll: true })
                                    }
                                >
                                    {t('notifications.sendTest')}
                                </Button>
                                <Button variant="outline" size="sm" asChild>
                                    <Link href={`/notifications/${channel.id}/edit`}>{t('notifications.edit')}</Link>
                                </Button>
                            </div>
                        );
                    }}
                </WindowedList>
            )}
        </>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
