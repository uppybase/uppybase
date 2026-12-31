import { EmptyState } from '@/components/empty-state';
import { Head, Link } from '@inertiajs/react';
import { Boxes, ChevronRight, Plus } from 'lucide-react';
import { useState, type ReactNode } from 'react';

import { NoMatch } from '@/components/no-match';
import { ReportIncidentDialog } from '@/components/incident-report';
import { RowActions } from '@/components/row-actions';
import { SearchInput } from '@/components/search-input';
import { ManagedByBadge } from '@/components/managed-by';
import { DeleteServiceDialog, ServiceMenuItems } from '@/components/service-actions';
import { RoleChip, RoleDetail } from '@/components/service-roles';
import { MutedLabel, ServiceStatusDot, ServiceStatusLabel } from '@/components/service-status';
import { ServiceTabs } from '@/components/service-tabs';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { WindowedList } from '@/components/windowed-list';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useLive } from '@/hooks/use-live';
import { useUrlFilters } from '@/hooks/use-url-filters';
import { AppLayout } from '@/layouts/app-layout';
import { t } from '@/lib/i18n';
import { matchesWords } from '@/lib/search';
import { cn } from '@/lib/utils';
import type { ServiceStatus, ServiceSummary } from '@/types/services';

// A paused or unchecked service asks for nothing, as on the dashboard.
const healthy: ServiceStatus[] = ['up', 'pending', 'paused'];
/** A list this short is in view at once, and a search field only clutter. */
const SEARCH_FROM = 5;
/** What a folded service measures, until it has been drawn. */
const ROW_HEIGHT = 57;
/** Groups are often small, so the first few are drawn at once. */
const DRAWN_GROUPS = 10;

interface Props {
    services: ServiceSummary[];
    /** How many subscribers of status pages an email about each service would reach, where that is anyone. */
    reach: Record<string, number>;
}

export default function Index({ services, reach }: Props) {
    useLive(['services']);
    const isAdmin = useIsAdmin();
    const { filters, set, clear } = useUrlFilters(['search', 'problems']);
    const onlyProblems = filters.problems !== '';
    const shown = services.filter(
        (service) =>
            (!onlyProblems || !healthy.includes(service.status)) &&
            matchesWords(filters.search, [
                service.name,
                service.group,
                ...service.roles.flatMap((role) => role.monitors.map((monitor) => monitor.name)),
            ]),
    );
    const groups = [...new Set(shown.map((service) => service.group))].sort(
        (a, b) => Number(a === null) - Number(b === null) || (a ?? '').localeCompare(b ?? ''),
    );
    const isGrouped = groups.some((group) => group !== null);

    return (
        <>
            <Head title={t('services.title')} />

            <div className="flex flex-wrap items-center justify-between gap-4">
                <div className="flex flex-wrap items-center gap-4">
                    <h1 className="text-2xl font-semibold tracking-tight">{t('services.title')}</h1>
                    <ServiceTabs />
                </div>
                <div className="flex flex-wrap items-center gap-4">
                    {services.length > SEARCH_FROM && (
                        <div role="search">
                            <SearchInput
                                label={t('services.search')}
                                value={filters.search}
                                onChange={(term) => set('search', term)}
                            />
                        </div>
                    )}
                    {services.length > 0 && (
                        <label className="flex cursor-pointer items-center gap-2 text-sm">
                            <Checkbox
                                checked={onlyProblems}
                                onCheckedChange={(checked) => set('problems', checked === true ? '1' : '')}
                            />
                            {t('services.onlyProblems')}
                        </label>
                    )}
                    {isAdmin && (
                        <Button asChild size="sm">
                            <Link href="/services/create">
                                <Plus /> {t('services.new')}
                            </Link>
                        </Button>
                    )}
                </div>
            </div>

            {services.length === 0 ? (
                <EmptyState
                    className="mt-6"
                    icon={Boxes}
                    title={t('services.empty.title')}
                    description={t('services.empty.description')}
                >
                    {isAdmin && (
                        <Button asChild size="sm" variant="outline">
                            <Link href="/services/create">
                                <Plus /> {t('services.new')}
                            </Link>
                        </Button>
                    )}
                </EmptyState>
            ) : shown.length === 0 && filters.search !== '' ? (
                <NoMatch className="mt-6" text={t('services.noMatch')} action={t('services.showAll')} onClear={clear} />
            ) : shown.length === 0 ? (
                <p className="mt-6 rounded-xl border border-dashed px-6 py-12 text-center text-sm text-muted-foreground">
                    {t('services.noProblems')}
                </p>
            ) : (
                groups.map((group, index) => (
                    <section key={group ?? ''} className="mt-6">
                        {isGrouped && (
                            <h2 className="mb-2 text-xs font-medium tracking-wide text-subtle uppercase">
                                {group ?? t('services.ungrouped')}
                            </h2>
                        )}
                        <WindowedList
                            items={shown.filter((service) => service.group === group)}
                            total={shown.length}
                            startsBelow={index >= DRAWN_GROUPS}
                            rowHeight={ROW_HEIGHT}
                            className="rounded-xl border bg-card"
                            rowsClassName="divide-y"
                        >
                            {(service) => (
                                <ServiceRow
                                    key={service.id}
                                    service={service}
                                    reach={reach[service.id] ?? 0}
                                    isAdmin={isAdmin}
                                />
                            )}
                        </WindowedList>
                    </section>
                ))
            )}
        </>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function ServiceRow({ service, reach, isAdmin }: { service: ServiceSummary; reach: number; isAdmin: boolean }) {
    const hasProblem = !healthy.includes(service.status);
    // A service with a problem opens by itself; a click after that is the person's own choice.
    const [choice, setChoice] = useState<boolean | null>(null);
    const isOpen = choice ?? hasProblem;
    const [isDeleting, setIsDeleting] = useState(false);
    const [isReporting, setIsReporting] = useState(false);
    const url = `/services/${service.id}`;

    return (
        <div role="listitem">
            <div className="flex flex-wrap items-center gap-x-4 gap-y-2 px-5 py-3">
                <button
                    type="button"
                    aria-expanded={isOpen}
                    aria-label={t(isOpen ? 'services.collapse' : 'services.expand', { name: service.name })}
                    onClick={() => setChoice(!isOpen)}
                    className="rounded-sm text-muted-foreground outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                >
                    <ChevronRight className={cn('size-4 transition-transform', isOpen && 'rotate-90')} />
                </button>
                <ServiceStatusDot status={service.status} />
                <Link href={url} className="font-medium hover:underline">
                    {service.name}
                </Link>
                {service.muted_at && <MutedLabel />}
                <ManagedByBadge managedBy={service.managed_by} iconOnly />
                <div className="flex flex-wrap items-center gap-2 max-md:hidden">
                    {service.roles.map((role) => (
                        <RoleChip key={role.id} role={role} />
                    ))}
                </div>
                <span className="ml-auto flex flex-wrap items-center justify-end gap-x-3 gap-y-1">
                    {service.cause ? (
                        <span className="text-xs text-muted-foreground">
                            {t('services.dependencies.because')}{' '}
                            <Link href={`/services/${service.cause.id}`} className="font-medium hover:underline">
                                {service.cause.name}
                            </Link>
                        </span>
                    ) : (
                        service.depends_on.length > 0 && (
                            <span className="text-xs text-muted-foreground max-md:hidden">
                                {t('services.dependencies.needs', {
                                    names: service.depends_on.map((other) => other.name).join(', '),
                                })}
                            </span>
                        )
                    )}
                    <ServiceStatusLabel status={service.status} className="text-xs" />
                </span>
                {isAdmin && (
                    <RowActions label={t('services.actions', { name: service.name })}>
                        <ServiceMenuItems
                            service={service}
                            onReport={() => setIsReporting(true)}
                            onDelete={() => setIsDeleting(true)}
                        />
                    </RowActions>
                )}
                {isAdmin && (
                    <ReportIncidentDialog
                        service={service}
                        reach={reach}
                        open={isReporting}
                        onOpenChange={setIsReporting}
                    />
                )}
                {isAdmin && <DeleteServiceDialog service={service} open={isDeleting} onOpenChange={setIsDeleting} />}
            </div>
            {isOpen && (
                <ul className="divide-y border-t bg-background/40">
                    {service.roles.map((role) => (
                        <RoleDetail key={role.id} role={role} />
                    ))}
                </ul>
            )}
        </div>
    );
}
