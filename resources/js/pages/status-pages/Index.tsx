import { ManagedByBadge } from '@/components/managed-by';
import { EmptyState } from '@/components/empty-state';
import { Head, Link } from '@inertiajs/react';
import { ExternalLink, Globe, Megaphone, PanelTop, Plus } from 'lucide-react';
import type { ReactNode } from 'react';

import { NoMatch } from '@/components/no-match';
import { SearchInput } from '@/components/search-input';
import { StatusDot, type DisplayStatus } from '@/components/status-dot';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { WindowedList } from '@/components/windowed-list';
import { useUrlFilters } from '@/hooks/use-url-filters';
import { AppLayout } from '@/layouts/app-layout';
import { t } from '@/lib/i18n';
import { matchesWords } from '@/lib/search';
import type { OverallStatus, StatusPageSummary } from '@/types';

const dots: Record<OverallStatus, DisplayStatus> = {
    operational: 'up',
    partial_outage: 'degraded',
    major_outage: 'down',
    maintenance: 'maintenance',
    unknown: 'pending',
};

function overallLabel(overall: OverallStatus): string {
    return overall === 'maintenance' ? t('maintenance.public.overall') : t(`status.overall.${overall}`);
}

/** A list this short is in view at once, and a search field only clutter. */
const SEARCH_FROM = 5;
/** What a page measures in the list, until it has been drawn. */
const ROW_HEIGHT = 77;

export default function Index({ pages }: { pages: StatusPageSummary[] }) {
    const { filters, set, clear } = useUrlFilters(['search', 'problems', 'published']);
    const shown = pages.filter(
        (page) =>
            (!filters.problems || page.overall === 'partial_outage' || page.overall === 'major_outage') &&
            (!filters.published || page.published) &&
            matchesWords(filters.search, [page.name, page.slug, page.custom_domain]),
    );

    return (
        <>
            <Head title={t('statusPages.title')} />

            <div className="flex flex-wrap items-start justify-between gap-4">
                <div>
                    <h1 className="text-2xl font-semibold tracking-tight">{t('statusPages.title')}</h1>
                    <p className="mt-1 text-sm text-muted-foreground">{t('statusPages.description')}</p>
                </div>
                <div className="flex flex-wrap gap-2">
                    {pages.length > 1 && (
                        <Button asChild size="sm" variant="outline">
                            <Link href="/announcements">
                                <Megaphone /> {t('statusPages.announceMany')}
                            </Link>
                        </Button>
                    )}
                    <Button asChild size="sm">
                        <Link href="/status-pages/create">
                            <Plus /> {t('statusPages.new')}
                        </Link>
                    </Button>
                </div>
            </div>

            {pages.length > SEARCH_FROM && (
                <div role="search" className="mt-4 flex flex-wrap items-center gap-x-4 gap-y-2">
                    <SearchInput
                        label={t('statusPages.search')}
                        value={filters.search}
                        onChange={(term) => set('search', term)}
                    />
                    <Toggle
                        label={t('statusPages.onlyProblems')}
                        checked={filters.problems !== ''}
                        onChange={(checked) => set('problems', checked ? '1' : '')}
                    />
                    <Toggle
                        label={t('statusPages.onlyPublished')}
                        checked={filters.published !== ''}
                        onChange={(checked) => set('published', checked ? '1' : '')}
                    />
                </div>
            )}

            {pages.length === 0 ? (
                <EmptyState
                    className="mt-6"
                    icon={PanelTop}
                    title={t('statusPages.empty.title')}
                    description={t('statusPages.empty.description')}
                />
            ) : shown.length === 0 ? (
                <NoMatch
                    className="mt-6"
                    text={t('statusPages.noMatch')}
                    action={t('statusPages.showAll')}
                    onClear={clear}
                />
            ) : (
                <WindowedList
                    items={shown}
                    rowHeight={ROW_HEIGHT}
                    className="mt-6 rounded-xl border bg-card"
                    rowsClassName="divide-y"
                >
                    {(page) => (
                        <div role="listitem" key={page.id} className="flex flex-wrap items-center gap-4 px-5 py-4">
                            <div className="min-w-0 flex-1 basis-60">
                                <div className="flex items-center gap-2">
                                    <StatusDot status={dots[page.overall]} still />
                                    <span className="truncate font-medium">{page.name}</span>
                                    <ManagedByBadge managedBy={page.managed_by} iconOnly />
                                    {!page.published && (
                                        <span className="rounded-full border px-1.5 text-[11px] text-muted-foreground">
                                            {t('statusPages.draft')}
                                        </span>
                                    )}
                                </div>
                                <div className="mt-0.5 flex flex-wrap items-center gap-x-3 pl-[1.125rem] text-xs text-muted-foreground">
                                    <span>{overallLabel(page.overall)}</span>
                                    <span className="font-mono">/status/{page.slug}</span>
                                    {page.custom_domain && (
                                        <span className="flex items-center gap-1 font-mono">
                                            <Globe className="size-3" />
                                            https://{page.custom_domain}
                                        </span>
                                    )}
                                    {page.services_count > 0 && (
                                        <span className="text-subtle">
                                            {t(
                                                page.services_count === 1
                                                    ? 'statusPages.service'
                                                    : 'statusPages.serviceCount',
                                                { count: page.services_count },
                                            )}
                                        </span>
                                    )}
                                    <span className="text-subtle">
                                        {t(page.monitors_count === 1 ? 'statusPages.monitor' : 'statusPages.monitors', {
                                            count: page.monitors_count,
                                        })}
                                    </span>
                                </div>
                            </div>
                            {page.published && (
                                <Button variant="outline" size="sm" asChild>
                                    <a href={`/status/${page.slug}`} target="_blank" rel="noreferrer">
                                        <ExternalLink /> {t('statusPages.view')}
                                    </a>
                                </Button>
                            )}
                            <Button variant="outline" size="sm" asChild>
                                <Link href={`/status-pages/${page.id}/edit`}>{t('statusPages.edit')}</Link>
                            </Button>
                        </div>
                    )}
                </WindowedList>
            )}
        </>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function Toggle({
    label,
    checked,
    onChange,
}: {
    label: string;
    checked: boolean;
    onChange: (checked: boolean) => void;
}) {
    return (
        <label className="flex cursor-pointer items-center gap-2 text-sm">
            <Checkbox checked={checked} onCheckedChange={(next) => onChange(next === true)} />
            {label}
        </label>
    );
}
