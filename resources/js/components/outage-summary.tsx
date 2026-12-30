import { Link } from '@inertiajs/react';
import { Boxes, FolderClosed, Layers, Tag, type LucideIcon } from 'lucide-react';
import type { ReactNode } from 'react';

import { filterHref } from '@/components/monitor-filters';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { t } from '@/lib/i18n';

interface SharedTrait {
    kind: 'tag' | 'environment' | 'group' | 'service';
    id: string;
    name: string;
    down: number;
    total: number;
}

/** A large outage from above; only there while more is down than the list below it holds. */
export interface Outage {
    down: number;
    groups: number;
    status_pages: number;
    /** What stands out among the monitors that are down. */
    shared: SharedTrait[];
}

const icons: Record<SharedTrait['kind'], LucideIcon> = {
    tag: Tag,
    environment: Layers,
    group: FolderClosed,
    service: Boxes,
};

export function OutageSummary({ outage }: { outage: Outage }) {
    const isAdmin = useIsAdmin();
    const pages =
        outage.status_pages === 0
            ? t('dashboard.outage.statusPages.none')
            : outage.status_pages === 1
              ? t('dashboard.outage.statusPages.one')
              : t('dashboard.outage.statusPages.other', { count: outage.status_pages });

    return (
        <section
            aria-labelledby="outage"
            className="mt-6 rounded-xl border border-status-down/30 bg-status-down/10 px-5 py-4"
        >
            <h2 id="outage" className="font-semibold">
                <Quiet href={filterHref({ status: 'down' })}>
                    {t('dashboard.outage.title', { count: outage.down })}
                </Quiet>
            </h2>
            <ul className="mt-1 flex flex-wrap gap-x-4 gap-y-1 text-sm text-muted-foreground">
                {outage.groups > 0 && (
                    <li>
                        {outage.groups === 1
                            ? t('dashboard.outage.groups.one')
                            : t('dashboard.outage.groups.other', { count: outage.groups })}
                    </li>
                )}
                <li>
                    {isAdmin && outage.status_pages > 0 ? (
                        <Quiet href="/status-pages?problems=1&published=1">{pages}</Quiet>
                    ) : (
                        pages
                    )}
                </li>
                {isAdmin && outage.status_pages > 0 && (
                    <li>
                        <Link
                            href="/announcements/create?outage=true"
                            className="rounded-sm font-medium text-foreground underline underline-offset-4 outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
                        >
                            {t('dashboard.outage.announce')}
                        </Link>
                    </li>
                )}
            </ul>

            {outage.shared.length === 0 ? (
                <p className="mt-3 text-sm text-muted-foreground">{t('dashboard.outage.nothingShared')}</p>
            ) : (
                <>
                    <h3 className="mt-4 text-xs font-medium tracking-wide text-subtle uppercase">
                        {t('dashboard.outage.shared')}
                    </h3>
                    <ul className="mt-2 grid gap-1.5 text-sm">
                        {outage.shared.map((trait) => {
                            const Icon = icons[trait.kind];

                            return (
                                <li key={`${trait.kind}-${trait.id}`} className="flex min-w-0 items-center gap-2">
                                    <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                                    <Link href={hrefOf(trait)} className="truncate font-medium hover:underline">
                                        <span className="font-normal text-muted-foreground">
                                            {t(`dashboard.outage.kinds.${trait.kind}`)}
                                        </span>{' '}
                                        {trait.name}
                                    </Link>
                                    <span className="shrink-0 text-muted-foreground tabular-nums">
                                        {t('dashboard.outage.downOf', { down: trait.down, total: trait.total })}
                                    </span>
                                </li>
                            );
                        })}
                    </ul>
                    <p className="mt-2 text-xs text-muted-foreground">{t('dashboard.outage.sharedHint')}</p>
                </>
            )}
        </section>
    );
}

function hrefOf({ kind, id, name }: SharedTrait): string {
    switch (kind) {
        case 'service':
            return `/services/${id}`;
        case 'group':
            return `/groups/${id}`;
        default:
            return filterHref({ [kind]: name, status: 'down' });
    }
}

function Quiet({ href, children }: { href: string; children: ReactNode }) {
    return (
        <Link
            href={href}
            className="rounded-sm outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
        >
            {children}
        </Link>
    );
}
