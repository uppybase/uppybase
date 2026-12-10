import { Head, Link, router } from '@inertiajs/react';
import { Boxes, ChevronRight, Pause, Pencil, Play, Plus } from 'lucide-react';
import { useState, type ReactNode } from 'react';

import { RowActions } from '@/components/row-actions';
import { RoleChip, RoleDetail } from '@/components/service-roles';
import { ServiceStatusDot, ServiceStatusLabel } from '@/components/service-status';
import { ServiceTabs } from '@/components/service-tabs';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { DropdownMenuItem } from '@/components/ui/dropdown-menu';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { ServiceStatus, ServiceSummary } from '@/types/services';

const healthy: ServiceStatus[] = ['up', 'pending'];

export default function Index({ services }: { services: ServiceSummary[] }) {
    useLive(['services']);
    const isAdmin = useIsAdmin();
    const [onlyProblems, setOnlyProblems] = useState(false);
    const shown = onlyProblems ? services.filter((service) => !healthy.includes(service.status)) : services;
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
                    {services.length > 0 && (
                        <label className="flex cursor-pointer items-center gap-2 text-sm">
                            <Checkbox
                                checked={onlyProblems}
                                onCheckedChange={(checked) => setOnlyProblems(checked === true)}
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
                <div className="mt-6 flex flex-col items-center gap-3 rounded-xl border border-dashed px-6 py-20 text-center">
                    <span className="flex size-10 items-center justify-center rounded-full bg-brand-soft text-brand">
                        <Boxes className="size-5" />
                    </span>
                    <h2 className="font-medium">{t('services.empty.title')}</h2>
                    <p className="max-w-md text-sm text-muted-foreground">{t('services.empty.description')}</p>
                    {isAdmin && (
                        <Button asChild size="sm" variant="outline" className="mt-2">
                            <Link href="/services/create">
                                <Plus /> {t('services.new')}
                            </Link>
                        </Button>
                    )}
                </div>
            ) : shown.length === 0 ? (
                <p className="mt-6 rounded-xl border border-dashed px-6 py-12 text-center text-sm text-muted-foreground">
                    {t('services.noProblems')}
                </p>
            ) : (
                groups.map((group) => (
                    <section key={group ?? ''} className="mt-6">
                        {isGrouped && (
                            <h2 className="mb-2 text-xs font-medium tracking-wide text-subtle uppercase">
                                {group ?? t('services.ungrouped')}
                            </h2>
                        )}
                        <ul className="divide-y rounded-xl border bg-card">
                            {shown
                                .filter((service) => service.group === group)
                                .map((service) => (
                                    <ServiceRow key={service.id} service={service} isAdmin={isAdmin} />
                                ))}
                        </ul>
                    </section>
                ))
            )}
        </>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function ServiceRow({ service, isAdmin }: { service: ServiceSummary; isAdmin: boolean }) {
    const hasProblem = !healthy.includes(service.status);
    // A service with a problem opens by itself; a click after that is the person's own choice.
    const [choice, setChoice] = useState<boolean | null>(null);
    const isOpen = choice ?? hasProblem;
    const url = `/services/${service.id}`;

    return (
        <li>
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
                <div className="flex flex-wrap items-center gap-2 max-md:hidden">
                    {service.roles.map((role) => (
                        <RoleChip key={role.id} role={role} />
                    ))}
                </div>
                <ServiceStatusLabel status={service.status} className="ml-auto text-xs" />
                {isAdmin && (
                    <RowActions label={t('services.actions', { name: service.name })}>
                        <DropdownMenuItem onSelect={() => router.visit(`${url}/edit`)}>
                            <Pencil /> {t('services.edit')}
                        </DropdownMenuItem>
                        {service.paused ? (
                            <DropdownMenuItem onSelect={() => router.delete(`${url}/pause`, { preserveScroll: true })}>
                                <Play /> {t('services.resume')}
                            </DropdownMenuItem>
                        ) : (
                            <DropdownMenuItem
                                onSelect={() => router.post(`${url}/pause`, {}, { preserveScroll: true })}
                            >
                                <Pause /> {t('services.pause')}
                            </DropdownMenuItem>
                        )}
                    </RowActions>
                )}
            </div>
            {isOpen && (
                <ul className="divide-y border-t bg-background/40">
                    {service.roles.map((role) => (
                        <RoleDetail key={role.id} role={role} />
                    ))}
                </ul>
            )}
        </li>
    );
}
