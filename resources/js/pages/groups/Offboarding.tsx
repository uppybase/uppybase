import { Head, Link, router, useForm, usePage } from '@inertiajs/react';
import { ChevronLeft, FileCode, Trash2, Undo2 } from 'lucide-react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { Field } from '@/components/field';
import { ManagedByBadge, managerName } from '@/components/managed-by';
import { Section } from '@/components/section';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { AppLayout } from '@/layouts/app-layout';
import { formatDateTime } from '@/lib/format';
import { t, type MessageKey } from '@/lib/i18n';
import type { ManagedBy, MonitorGroup } from '@/types';

interface Thing {
    id: string;
    name: string;
    managed_by?: ManagedBy | null;
}

interface Split<T extends Thing = Thing> {
    /** What is about this group alone. */
    own: T[];
    /** What others have a part in too. */
    shared: T[];
}

interface Props {
    group: MonitorGroup;
    /** Stands for what this page shows; the server refuses once the group has other things. */
    seen: string;
    monitors: { total: number; running: number };
    services: Split<Thing & { monitors: number }>;
    statusPages: Split<Thing & { published: boolean; subscribers: number }>;
    maintenance: Split;
    channels: Split;
    automations: Thing[];
    /** The tools that keep something of this group, and how much. */
    kept: { managed_by: ManagedBy; count: number }[];
    offboarding: {
        started_by: string | null;
        created_at: string;
        /** How many of them taking back switches on again. */
        monitors: number;
        status_pages: number;
        /** What the first step switched off and is no longer only of this group. */
        outside: { monitors: Thing[]; status_pages: Thing[] };
    } | null;
}

/** How many of a kind are named before someone asks for the rest. */
const SHOWN = 10;

export default function Offboarding(props: Props) {
    const { group, monitors, services, statusPages, maintenance, channels, automations, kept } = props;
    const error = usePage().props.errors?.offboarding;
    const subscribers = statusPages.own.reduce((sum, page) => sum + page.subscribers, 0);
    const hasShared = [services, statusPages, maintenance, channels].some(({ shared }) => shared.length > 0);

    return (
        <div className="mx-auto grid max-w-3xl gap-6">
            <Head title={t('offboarding.title', { name: group.name })} />

            <div>
                <Link
                    href={`/groups/${group.id}`}
                    className="inline-flex items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
                >
                    <ChevronLeft className="size-4" /> {group.name}
                </Link>
                <h1 className="mt-2 text-2xl font-semibold tracking-tight wrap-anywhere">
                    {t('offboarding.title', { name: group.name })}
                </h1>
                <p className="mt-1 text-sm text-muted-foreground">{t('offboarding.description')}</p>
            </div>

            {error && (
                <p role="alert" className="rounded-xl border border-status-down/40 bg-status-down/10 px-4 py-3 text-sm">
                    {error}
                </p>
            )}

            {kept.length > 0 && <Kept kept={kept} />}

            <Section title={t('offboarding.own.title')} description={t('offboarding.own.description')}>
                <dl className="grid gap-4 text-sm">
                    <Kind label={t('nav.monitors')} count={monitors.total}>
                        {monitors.total > 0 && (
                            <Link
                                href={`/groups/${group.id}`}
                                className="text-muted-foreground underline underline-offset-4 hover:text-foreground"
                            >
                                {t('offboarding.seeMonitors')}
                            </Link>
                        )}
                    </Kind>
                    <Kind label={t('services.title')} count={services.own.length}>
                        <Names items={services.own} hrefOf={(id) => `/services/${id}`} />
                    </Kind>
                    <Kind label={t('nav.statusPages')} count={statusPages.own.length}>
                        <Names
                            items={statusPages.own}
                            hrefOf={(id) => `/status-pages/${id}/edit`}
                            noteOf={(page) =>
                                [
                                    !page.published && t('statusPages.draft'),
                                    page.subscribers > 0 && countOf('offboarding.subscribers', page.subscribers),
                                ]
                                    .filter(Boolean)
                                    .join(' · ')
                            }
                        />
                    </Kind>
                    <Kind label={t('offboarding.maintenance')} count={maintenance.own.length}>
                        <Names items={maintenance.own} hrefOf={(id) => `/maintenance/${id}/edit`} />
                    </Kind>
                    <Kind label={t('groupPage.channels')} count={channels.own.length}>
                        <Names items={channels.own} hrefOf={(id) => `/notifications/${id}/edit`} />
                    </Kind>
                </dl>
            </Section>

            {(hasShared || automations.length > 0) && (
                <Section title={t('offboarding.shared.title')} description={t('offboarding.shared.description')}>
                    <dl className="grid gap-4 text-sm">
                        {services.shared.length > 0 && (
                            <Kind label={t('services.title')} count={services.shared.length}>
                                <Names
                                    items={services.shared}
                                    hrefOf={(id) => `/services/${id}`}
                                    noteOf={(service) => countOf('offboarding.monitorsHere', service.monitors)}
                                />
                            </Kind>
                        )}
                        {statusPages.shared.length > 0 && (
                            <Kind label={t('nav.statusPages')} count={statusPages.shared.length}>
                                <Names
                                    items={statusPages.shared}
                                    hrefOf={(id) => `/status-pages/${id}/edit`}
                                    noteOf={(page) => (page.published ? '' : t('statusPages.draft'))}
                                />
                            </Kind>
                        )}
                        {maintenance.shared.length > 0 && (
                            <Kind label={t('offboarding.maintenance')} count={maintenance.shared.length}>
                                <Names items={maintenance.shared} hrefOf={(id) => `/maintenance/${id}/edit`} />
                            </Kind>
                        )}
                        {channels.shared.length > 0 && (
                            <Kind label={t('groupPage.channels')} count={channels.shared.length}>
                                <Names items={channels.shared} hrefOf={(id) => `/notifications/${id}/edit`} />
                            </Kind>
                        )}
                        {automations.length > 0 && (
                            <Kind label={t('offboarding.automations')} count={automations.length}>
                                <Names items={automations} hrefOf={(id) => `/automations/${id}/edit`} />
                            </Kind>
                        )}
                    </dl>
                </Section>
            )}

            <FirstStep {...props} />
            <SecondStep {...props} subscribers={subscribers} />
        </div>
    );
}

Offboarding.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function countOf(key: string, count: number): string {
    return t((count === 1 ? `${key}.one` : `${key}.other`) as MessageKey, { count });
}

function Kept({ kept }: { kept: Props['kept'] }) {
    return (
        <div className="flex items-start gap-3 rounded-xl border border-status-degraded/40 bg-status-degraded/10 px-4 py-3 text-sm">
            <FileCode aria-hidden className="mt-0.5 size-4 shrink-0 text-status-degraded" />
            <div>
                <p className="font-medium">{t('offboarding.kept.title')}</p>
                <p className="mt-1 text-muted-foreground">{t('offboarding.kept.description')}</p>
                <ul className="mt-2 grid gap-1">
                    {kept.map(({ managed_by, count }) => (
                        <li key={managerName(managed_by)}>
                            <span className="font-medium">{managerName(managed_by)}</span>:{' '}
                            {countOf('offboarding.kept.count', count)}
                        </li>
                    ))}
                </ul>
            </div>
        </div>
    );
}

/** Pauses and unpublishes, or puts back what that changed. */
function FirstStep({ group, seen, monitors, statusPages, offboarding }: Props) {
    const [leavesShared, setLeavesShared] = useState(false);
    const [isBusy, setIsBusy] = useState(false);
    const published = statusPages.own.filter((page) => page.published).length;
    const isRunning = monitors.running > 0 || published > 0;
    const url = `/groups/${group.id}/offboarding`;
    const options = {
        preserveScroll: true,
        onStart: () => setIsBusy(true),
        onFinish: () => setIsBusy(false),
        onSuccess: () => setLeavesShared(false),
    };

    return (
        <Section title={t('offboarding.first.title')} description={t('offboarding.first.description')}>
            {offboarding && (
                <p className="text-sm">
                    {t(offboarding.started_by ? 'offboarding.startedBy' : 'offboarding.started', {
                        name: offboarding.started_by ?? '',
                        time: formatDateTime(offboarding.created_at),
                    })}{' '}
                    {t('offboarding.first.changed', {
                        monitors: countOf('offboarding.monitors', offboarding.monitors),
                        pages: countOf('offboarding.pages', offboarding.status_pages),
                    })}
                </p>
            )}
            {offboarding && isRunning && (
                <p className="text-sm text-status-degraded">{t('offboarding.first.runningAgain')}</p>
            )}
            {(!offboarding || isRunning) && (
                <p className="text-sm">
                    {t('offboarding.first.will', {
                        monitors: countOf('offboarding.monitors', monitors.running),
                        pages: countOf('offboarding.pages', published),
                    })}{' '}
                    <span className="text-muted-foreground">{t('offboarding.first.incidents')}</span>
                </p>
            )}
            {statusPages.shared.length > 0 && (
                <label className="flex items-start gap-3 text-sm">
                    <Checkbox
                        checked={leavesShared}
                        onCheckedChange={(checked) => setLeavesShared(checked === true)}
                        className="mt-0.5"
                    />
                    <span>
                        {countOf('offboarding.first.leaveShared', statusPages.shared.length)}
                        <span className="mt-0.5 block text-muted-foreground">
                            {t('offboarding.first.leaveSharedHint')}
                        </span>
                    </span>
                </label>
            )}
            <div className="flex flex-wrap gap-2">
                {(!offboarding || isRunning || leavesShared) && (
                    <Button
                        size="sm"
                        disabled={isBusy}
                        onClick={() => router.post(url, { seen, leave_shared_pages: leavesShared }, options)}
                    >
                        {t(
                            offboarding && !isRunning
                                ? 'offboarding.first.leaveOnly'
                                : offboarding
                                  ? 'offboarding.first.again'
                                  : 'offboarding.first.submit',
                        )}
                    </Button>
                )}
                {offboarding && (
                    <Button size="sm" variant="outline" disabled={isBusy} onClick={() => router.delete(url, options)}>
                        <Undo2 /> {t('offboarding.first.takeBack')}
                    </Button>
                )}
            </div>
        </Section>
    );
}

function SecondStep({
    group,
    seen,
    monitors,
    services,
    statusPages,
    maintenance,
    channels,
    offboarding,
    subscribers,
}: Props & { subscribers: number }) {
    const form = useForm({ name: '' });
    const outside = [...(offboarding?.outside.monitors ?? []), ...(offboarding?.outside.status_pages ?? [])];
    const hrefs = new Map([
        ...(offboarding?.outside.monitors ?? []).map(({ id }) => [id, `/monitors/${id}`] as const),
        ...(offboarding?.outside.status_pages ?? []).map(({ id }) => [id, `/status-pages/${id}/edit`] as const),
    ]);
    const isReady = offboarding && monitors.running === 0 && !statusPages.own.some((page) => page.published);

    function submit(event: FormEvent) {
        event.preventDefault();
        form.transform((data) => ({ ...data, seen }));
        form.post(`/groups/${group.id}/offboarding/completion`, { preserveScroll: 'errors' });
    }

    return (
        <Section title={t('offboarding.second.title')} description={t('offboarding.second.description')}>
            {!isReady ? (
                <p className="text-sm text-muted-foreground">{t('offboarding.second.notYet')}</p>
            ) : (
                <form onSubmit={submit} className="grid gap-4 text-sm">
                    <p>
                        {t('offboarding.second.will', {
                            things: [
                                countOf('offboarding.monitors', monitors.total),
                                services.own.length > 0 && countOf('offboarding.services', services.own.length),
                                statusPages.own.length > 0 && countOf('offboarding.pages', statusPages.own.length),
                                maintenance.own.length > 0 && countOf('offboarding.windows', maintenance.own.length),
                                channels.own.length > 0 && countOf('offboarding.channels', channels.own.length),
                            ]
                                .filter(Boolean)
                                .join(', '),
                        })}
                    </p>
                    {outside.length > 0 && (
                        <div className="grid gap-2">
                            <p>{t('offboarding.second.outside')}</p>
                            <Names items={outside} hrefOf={(id) => hrefs.get(id) ?? ''} />
                        </div>
                    )}
                    {subscribers > 0 && <p>{countOf('offboarding.second.subscribers', subscribers)}</p>}
                    <p className="text-muted-foreground">
                        {t('offboarding.second.lost')}{' '}
                        <Link href="/settings/backups" className="text-foreground underline underline-offset-4">
                            {t('offboarding.second.backup')}
                        </Link>
                        {' · '}
                        <Link href="/settings/import" className="text-foreground underline underline-offset-4">
                            {t('offboarding.second.export')}
                        </Link>
                    </p>
                    <Field
                        name="name"
                        label={t('offboarding.second.confirm', { name: group.name })}
                        value={form.data.name}
                        error={form.errors.name}
                        autoComplete="off"
                        onChange={(event) => form.setData('name', event.target.value)}
                        className="max-w-sm"
                    />
                    <Button
                        type="submit"
                        size="sm"
                        variant="destructive"
                        disabled={form.processing || form.data.name.trim() !== group.name}
                        className="justify-self-start"
                    >
                        <Trash2 /> {t('offboarding.second.submit')}
                    </Button>
                </form>
            )}
        </Section>
    );
}

function Kind({ label, count, children }: { label: string; count: number; children: ReactNode }) {
    return (
        <div className="grid gap-x-4 gap-y-1 sm:grid-cols-[11rem_minmax(0,1fr)]">
            <dt className="text-muted-foreground">
                {label} <span className="ml-1 font-mono text-foreground tabular-nums">{count}</span>
            </dt>
            <dd className="min-w-0">{children}</dd>
        </div>
    );
}

function Names<T extends Thing>({
    items,
    hrefOf,
    noteOf,
}: {
    items: T[];
    hrefOf: (id: string) => string;
    noteOf?: (item: T) => string;
}) {
    const [isOpen, setIsOpen] = useState(false);

    return (
        <ul className="grid gap-1">
            {(isOpen ? items : items.slice(0, SHOWN)).map((item) => {
                const note = noteOf?.(item);

                return (
                    <li key={item.id} className="flex min-w-0 flex-wrap items-center gap-x-2">
                        <Link href={hrefOf(item.id)} className="max-w-full truncate hover:underline">
                            {item.name}
                        </Link>
                        {note && <span className="text-xs text-muted-foreground">{note}</span>}
                        <ManagedByBadge managedBy={item.managed_by} iconOnly />
                    </li>
                );
            })}
            {!isOpen && items.length > SHOWN && (
                <li>
                    <button
                        type="button"
                        onClick={() => setIsOpen(true)}
                        className="rounded-sm text-xs font-medium text-muted-foreground outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    >
                        {t('groupPage.showAll', { count: items.length })}
                    </button>
                </li>
            )}
        </ul>
    );
}
