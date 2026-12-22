import { router } from '@inertiajs/react';
import { CircleCheck, CircleX, ServerOff, TriangleAlert, Truck } from 'lucide-react';
import { useEffect, useState, type FormEvent, type ReactNode } from 'react';

import { CopyField } from '@/components/copy-field';
import { Field } from '@/components/field';
import { announceTakeover } from '@/components/installation-banner';
import { MoveSteps, type MoveStep } from '@/components/move-steps';
import { Section } from '@/components/section';
import { Segmented } from '@/components/segmented';
import { TakeoverProgress, isFinished, useTakeoverProgress } from '@/components/takeover-progress';
import { Time } from '@/components/time';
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
import {
    Dialog,
    DialogClose,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
    DialogTrigger,
} from '@/components/ui/dialog';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';
import { t } from '@/lib/i18n';
import { xsrfToken } from '@/lib/xsrf';
import type { Installation } from '@/types';
import type { MoveStatus, ServerMove, TakeoverProgress as Run } from '@/types/moves';

const INSTALL = 'curl -fsSL https://raw.githubusercontent.com/uppybase/uppybase/main/install.sh | sh -s --';

interface Props {
    server_move: ServerMove | null;
    /** Until when this server passes on what still reaches it, after a move away from it. */
    passes_on_until: string | null;
    /** Set on the server a move goes to: the address it copies from. */
    copies_from: string | null;
    /** Set once this server took the work over, until the move is closed. */
    took_over_from: string | null;
    /** The last copy or takeover on this server, if it ever ran one. */
    progress: Run | null;
    role: Installation['role'];
    /** Where this server is reached, which is what the new server is told to copy from. */
    address: string;
    confirms_with_code: boolean;
}

export default function Move(props: Props) {
    // A server that copies from another shows what it can do with that copy, and nothing about leaving.
    if (props.copies_from) {
        return <Destination from={props.copies_from} last={props.progress} address={props.address} />;
    }

    return props.took_over_from ? <Arrived from={props.took_over_from} /> : <Origin {...props} />;
}

Move.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function Origin({ server_move, passes_on_until, role, address, confirms_with_code }: Props) {
    useLive(['server_move', 'passes_on_until', 'role', 'copies_from'], 3000);

    // The code exists only in the answer that made it, so it lives here until the page is left.
    const [code, setCode] = useState<string | null>(null);
    const isOpen = server_move !== null && ['waiting', 'connected', 'handed_over'].includes(server_move.status);

    function prepared(next: string) {
        setCode(next);
        router.reload({ only: ['server_move'] });
    }

    return (
        <SettingsLayout title={t('move.title')} description={t('move.description')}>
            {!isOpen && role !== 'active' && server_move?.status !== 'completed' && <NotActive role={role} />}
            {!isOpen && role === 'active' && (
                <Section title={t('move.start.title')} description={t('move.start.description')}>
                    <ol className="grid list-decimal gap-1.5 pl-5 text-sm text-muted-foreground">
                        <li>{t('move.start.one')}</li>
                        <li>{t('move.start.two')}</li>
                        <li>{t('move.start.three')}</li>
                    </ol>
                    <div>
                        <Prepare confirmsWithCode={confirms_with_code} onPrepared={prepared} />
                    </div>
                </Section>
            )}

            {isOpen && server_move.status === 'waiting' && (
                <Section title={t('move.pair.title')} description={t('move.pair.description')}>
                    {code ? <Pairing code={code} address={address} /> : <CodeGone />}
                    <p className="text-sm text-muted-foreground">
                        <Time value={server_move.expires_at} format="minute">
                            {(time) => t('move.pair.expires', { time })}
                        </Time>
                    </p>
                </Section>
            )}

            {server_move && isUnderway(server_move) && <Progress serverMove={server_move} />}
            {server_move?.status === 'completed' && role === 'retired' && (
                <PassingOn until={passes_on_until} address={server_move.new_address} />
            )}
            {isOpen && <Cancel handedOver={server_move.status === 'handed_over'} />}
        </SettingsLayout>
    );
}

function Destination({ from, last, address }: { from: string; last: Run | null; address: string }) {
    const host = URL.canParse(from) ? new URL(from).host : from;
    // Set while this page follows a run. The page's own props are not asked again meanwhile,
    // because the tables behind them are being replaced.
    const [watching, setWatching] = useState(last !== null && last.error === null && last.step !== 'done');
    const [failed, setFailed] = useState(false);
    const progress = useTakeoverProgress(watching);
    const finished = isFinished(progress);
    const tookOverNow = progress?.kind === 'takeover' && progress.step === 'done';

    useEffect(() => {
        if (tookOverNow) {
            announceTakeover();
        }
    }, [tookOverNow]);

    async function copyAgain() {
        setFailed(false);

        try {
            const response = await fetch('/settings/move/copy', {
                method: 'POST',
                credentials: 'same-origin',
                headers: { Accept: 'application/json', 'X-XSRF-TOKEN': xsrfToken() },
            });

            // 409: a run is underway already, started from another tab or the terminal. Follow that one.
            if (response.ok || response.status === 409) {
                setWatching(true);
            } else {
                setFailed(true);
            }
        } catch {
            setFailed(true);
        }
    }

    if (watching) {
        const tookOver = progress?.kind === 'takeover' && progress.step === 'done';
        const copied = progress?.kind === 'copy' && progress.step === 'done';
        const title = tookOver ? 'doneTitle' : copied ? 'copiedTitle' : 'runningTitle';
        const description = tookOver ? 'doneDescription' : copied ? 'copiedDescription' : 'runningDescription';

        return (
            <SettingsLayout title={t('move.title')} description={t('move.description')}>
                <Section
                    title={t(`move.destination.${title}`)}
                    description={t(`move.destination.${description}`, { from: host })}
                >
                    <TakeoverProgress progress={progress} from={from} />
                    {tookOver && (
                        <p className="text-sm text-muted-foreground">{t('move.destination.next', { from })}</p>
                    )}
                    {finished && (
                        <div>
                            {/* A full page load: the session this page was opened with may be gone with the old tables. */}
                            <Button asChild>
                                <a href="/settings/move">
                                    {t(tookOver ? 'move.destination.signIn' : 'move.destination.reload')}
                                </a>
                            </Button>
                        </div>
                    )}
                </Section>
            </SettingsLayout>
        );
    }

    return (
        <SettingsLayout title={t('move.title')} description={t('move.description')}>
            <Section
                title={t('move.destination.title', { from: host })}
                description={t('move.destination.description')}
            >
                {last?.error && <TakeoverProgress progress={last} from={from} />}
                {last && !last.error && (
                    <p className="text-sm text-muted-foreground">
                        <Time value={last.updated_at} format="minute">
                            {(time) => t('move.destination.copyAgainHint', { time })}
                        </Time>
                    </p>
                )}
                {failed && (
                    <p role="alert" className="text-sm text-status-down">
                        {t('move.destination.failed')}
                    </p>
                )}
                <div className="flex flex-wrap gap-2">
                    <TakeOver host={host} address={address} onStarted={() => setWatching(true)} />
                    <Button variant="outline" onClick={() => void copyAgain()}>
                        {t('move.destination.copyAgain')}
                    </Button>
                </div>
            </Section>
            <Rehearsal />
            <Cancel handedOver={false} />
        </SettingsLayout>
    );
}

/**
 * Asks where the old server reaches this one before anything stops: that address is where it sends
 * what still arrives there, and one that leads back to the old server would lose heartbeats.
 */
function TakeOver({ host, address, onStarted }: { host: string; address: string; onStarted: () => void }) {
    const [open, setOpen] = useState(false);
    const [reachedAt, setReachedAt] = useState(address);
    const [error, setError] = useState<string>();
    const [notReached, setNotReached] = useState(false);
    const [processing, setProcessing] = useState(false);

    async function start(withoutPassingOn: boolean) {
        setProcessing(true);
        setError(undefined);

        try {
            const response = await fetch('/settings/move/takeover', {
                method: 'POST',
                credentials: 'same-origin',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-XSRF-TOKEN': xsrfToken(),
                },
                body: JSON.stringify({ address: reachedAt, without_passing_on: withoutPassingOn }),
            });

            // 409: a run is underway already, started from another tab or the terminal. Follow that one.
            if (response.ok || response.status === 409) {
                setOpen(false);
                onStarted();
            } else if (response.status === 422) {
                const invalid = ((await response.json()) as { errors?: Record<string, string[]> }).errors ?? {};
                setError(invalid.address?.[0] ?? t('move.destination.failed'));
                setNotReached(true);
            } else {
                setError(t('move.destination.failed'));
            }
        } catch {
            setError(t('move.destination.failed'));
        } finally {
            setProcessing(false);
        }
    }

    function submit(event: FormEvent) {
        event.preventDefault();
        void start(false);
    }

    return (
        <Dialog open={open} onOpenChange={setOpen}>
            <DialogTrigger asChild>
                <Button>
                    <Truck /> {t('move.destination.takeOver')}
                </Button>
            </DialogTrigger>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>{t('move.destination.takeOverTitle', { from: host })}</DialogTitle>
                    <DialogDescription>{t('move.destination.takeOverDescription', { from: host })}</DialogDescription>
                </DialogHeader>
                <form onSubmit={submit} className="grid gap-5">
                    <Field
                        name="address"
                        type="url"
                        label={t('move.destination.address')}
                        hint={t('move.destination.addressHint', { from: host })}
                        value={reachedAt}
                        error={error}
                        onChange={(event) => setReachedAt(event.target.value)}
                        className="font-mono"
                        required
                    />
                    {notReached && (
                        <p className="text-sm text-muted-foreground">
                            {t('move.destination.withoutPassingOnHint', { from: host })}{' '}
                            <button
                                type="button"
                                className="underline underline-offset-4 hover:text-foreground"
                                disabled={processing}
                                onClick={() => void start(true)}
                            >
                                {t('move.destination.withoutPassingOn')}
                            </button>
                        </p>
                    )}
                    <DialogFooter>
                        <DialogClose asChild>
                            <Button type="button" variant="ghost">
                                {t('move.destination.keep')}
                            </Button>
                        </DialogClose>
                        <Button type="submit" disabled={processing}>
                            {t('move.destination.takeOverSubmit')}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

/** What a server that was left still does for the one that took over, and the way to end it. */
function PassingOn({ until, address }: { until: string | null; address: string | null }) {
    if (!until) {
        return (
            <Section title={t('move.passingOn.closedTitle')} description={t('move.passingOn.closedDescription')}>
                {null}
            </Section>
        );
    }

    return (
        <Section
            title={t('move.passingOn.title')}
            description={t('move.passingOn.description', { address: address ?? '?' })}
        >
            <p className="text-sm text-muted-foreground">
                <Time value={until} format="minute">
                    {(time) => t('move.passingOn.until', { time })}
                </Time>
            </p>
            <Close description={t('move.close.origin')} />
        </Section>
    );
}

function Close({ description }: { description: string }) {
    return (
        <div>
            <AlertDialog>
                <AlertDialogTrigger asChild>
                    <Button variant="outline" size="sm">
                        {t('move.close.button')}
                    </Button>
                </AlertDialogTrigger>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>{t('move.close.title')}</AlertDialogTitle>
                        <AlertDialogDescription>{description}</AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel>{t('move.close.keep')}</AlertDialogCancel>
                        <AlertDialogAction
                            onClick={() => router.post('/settings/move/closure', {}, { preserveScroll: true })}
                        >
                            {t('move.close.submit')}
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </div>
    );
}

interface Arrival {
    name: string;
    is_status_page: boolean;
    answers: 'here' | 'there' | 'nobody';
    addresses: string[];
    ttl_seconds: number | null;
}

function ttl(seconds: number): string {
    if (seconds < 120) {
        return t('move.arrived.dns.seconds', { count: seconds });
    }
    if (seconds < 7200) {
        return t('move.arrived.dns.minutes', { count: Math.round(seconds / 60) });
    }

    return t('move.arrived.dns.hours', { count: Math.round(seconds / 3600) });
}

/** The server that took over: where the names of the installation point, and the way to close the move. */
function Arrived({ from }: { from: string }) {
    const host = URL.canParse(from) ? new URL(from).host : from;
    const [names, setNames] = useState<Arrival[] | null>(null);
    const [checking, setChecking] = useState(false);
    const [failed, setFailed] = useState(false);
    const allHere = names !== null && names.every((name) => name.answers === 'here');

    async function check() {
        setChecking(true);
        setFailed(false);

        try {
            const response = await fetch('/settings/move/arrivals', {
                method: 'POST',
                credentials: 'same-origin',
                headers: { Accept: 'application/json', 'X-XSRF-TOKEN': xsrfToken() },
            });

            if (response.ok) {
                setNames(((await response.json()) as { names: Arrival[] }).names);
            } else {
                setFailed(true);
            }
        } catch {
            setFailed(true);
        } finally {
            setChecking(false);
        }
    }

    return (
        <SettingsLayout title={t('move.title')} description={t('move.description')}>
            <Section
                title={t('move.arrived.title', { from: host })}
                description={t('move.arrived.description', { from: host })}
            >
                {null}
            </Section>
            <Section title={t('move.arrived.dns.title')} description={t('move.arrived.dns.description')}>
                {names && (
                    <ul className="grid gap-2" aria-live="polite">
                        {names.map((name) => (
                            <li key={name.name} className="flex gap-2 rounded-lg border p-3 text-sm">
                                {name.answers === 'here' ? (
                                    <CircleCheck className="mt-0.5 size-4 shrink-0 text-status-up" />
                                ) : name.answers === 'there' ? (
                                    <TriangleAlert className="mt-0.5 size-4 shrink-0 text-status-degraded" />
                                ) : (
                                    <CircleX className="mt-0.5 size-4 shrink-0 text-status-down" />
                                )}
                                <div className="grid min-w-0 gap-0.5">
                                    <p className="font-medium break-words">
                                        {name.name}{' '}
                                        <span className="font-normal text-subtle">
                                            {t(
                                                name.is_status_page
                                                    ? 'move.arrived.dns.statusPage'
                                                    : 'move.arrived.dns.installation',
                                            )}
                                        </span>
                                    </p>
                                    <p>{t(`move.arrived.dns.${name.answers}`)}</p>
                                    <p className="text-xs break-words text-subtle">
                                        {name.addresses.length > 0
                                            ? t('move.arrived.dns.addresses', {
                                                  addresses: name.addresses.join(', '),
                                              })
                                            : t('move.arrived.dns.unresolved')}
                                        {name.ttl_seconds !== null &&
                                            ` · ${t('move.arrived.dns.ttl', { time: ttl(name.ttl_seconds) })}`}
                                    </p>
                                </div>
                            </li>
                        ))}
                    </ul>
                )}
                {allHere && <p className="text-sm">{t('move.arrived.dns.allHere')}</p>}
                <p className="text-sm text-muted-foreground">
                    {t('move.arrived.dns.appUrl', { name: host, address: from })}
                </p>
                {failed && (
                    <p role="alert" className="text-sm text-status-down">
                        {t('move.arrived.dns.failed')}
                    </p>
                )}
                <div>
                    <Button variant="outline" onClick={() => void check()} disabled={checking}>
                        {t(
                            checking
                                ? 'move.arrived.dns.checking'
                                : names
                                  ? 'move.arrived.dns.again'
                                  : 'move.arrived.dns.check',
                        )}
                    </Button>
                </div>
            </Section>
            <Close description={t('move.close.arrived')} />
        </SettingsLayout>
    );
}

interface Rehearsed {
    id: string;
    name: string;
    works_here: boolean;
    message: string | null;
    was_up: boolean;
}

/** Every monitor checked once from this server, so what will not work from here shows before the takeover. */
function Rehearsal() {
    const [monitors, setMonitors] = useState<Rehearsed[] | null>(null);
    const [running, setRunning] = useState(false);
    const [failed, setFailed] = useState(false);
    const failing = monitors?.filter((monitor) => !monitor.works_here) ?? [];

    async function run() {
        setRunning(true);
        setFailed(false);

        try {
            const response = await fetch('/settings/move/rehearsal', {
                method: 'POST',
                credentials: 'same-origin',
                headers: { Accept: 'application/json', 'X-XSRF-TOKEN': xsrfToken() },
            });

            if (response.ok) {
                setMonitors(((await response.json()) as { monitors: Rehearsed[] }).monitors);
            } else {
                setFailed(true);
            }
        } catch {
            setFailed(true);
        } finally {
            setRunning(false);
        }
    }

    return (
        <Section title={t('move.destination.rehearse.title')} description={t('move.destination.rehearse.description')}>
            {monitors && (
                <div className="grid gap-3" aria-live="polite">
                    {monitors.length === 0 && (
                        <p className="text-sm text-muted-foreground">{t('move.destination.rehearse.none')}</p>
                    )}
                    {monitors.length > 0 && failing.length === 0 && (
                        <p className="flex items-center gap-2 text-sm">
                            <CircleCheck className="size-4 shrink-0 text-status-up" />
                            {t('move.destination.rehearse.allWork', { count: monitors.length })}
                        </p>
                    )}
                    {failing.length > 0 && (
                        <>
                            <p className="text-sm font-medium">
                                {t('move.destination.rehearse.some', {
                                    failing: failing.length,
                                    count: monitors.length,
                                })}
                            </p>
                            <ul className="grid gap-2">
                                {failing.map((monitor) => (
                                    <li key={monitor.id} className="flex gap-2 rounded-lg border p-3 text-sm">
                                        <CircleX className="mt-0.5 size-4 shrink-0 text-status-down" />
                                        <div className="grid min-w-0 gap-0.5">
                                            <p className="font-medium">{monitor.name}</p>
                                            {monitor.message && (
                                                <p className="break-words text-muted-foreground">{monitor.message}</p>
                                            )}
                                            <p className="text-xs text-subtle">
                                                {t(
                                                    monitor.was_up
                                                        ? 'move.destination.rehearse.upThere'
                                                        : 'move.destination.rehearse.downThere',
                                                )}
                                            </p>
                                        </div>
                                    </li>
                                ))}
                            </ul>
                            {failing.some((monitor) => monitor.was_up) && (
                                <p className="text-sm text-muted-foreground">{t('move.destination.rehearse.hint')}</p>
                            )}
                        </>
                    )}
                </div>
            )}
            {failed && (
                <p role="alert" className="text-sm text-status-down">
                    {t('move.destination.rehearse.failed')}
                </p>
            )}
            <div>
                <Button variant="outline" onClick={() => void run()} disabled={running}>
                    {t(
                        running
                            ? 'move.destination.rehearse.running'
                            : monitors
                              ? 'move.destination.rehearse.again'
                              : 'move.destination.rehearse.button',
                    )}
                </Button>
            </div>
        </Section>
    );
}

function isUnderway(serverMove: ServerMove): serverMove is ServerMove & { status: Exclude<MoveStatus, 'waiting'> } {
    return serverMove.status !== 'waiting';
}

function NotActive({ role }: { role: Installation['role'] }) {
    return (
        <div role="note" className="flex gap-3 rounded-xl border bg-card p-4">
            <ServerOff className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
            <p className="text-sm text-muted-foreground">{t(`move.notActive.${role}`)}</p>
        </div>
    );
}

function Pairing({ code, address }: { code: string; address: string }) {
    const [way, setWay] = useState<'browser' | 'terminal'>('browser');

    return (
        <div className="grid gap-5">
            <div role="note" className="flex gap-3 rounded-lg border border-status-degraded/40 p-3">
                <TriangleAlert className="mt-0.5 size-4 shrink-0 text-status-degraded" />
                <p className="text-sm text-muted-foreground">{t('move.pair.once')}</p>
            </div>

            <div className="grid gap-1.5">
                <p className="text-sm font-medium">{t('move.pair.code')}</p>
                <CopyField value={code} label={t('move.pair.copyCode')} />
            </div>
            <div className="grid gap-1.5">
                <p className="text-sm font-medium">{t('move.pair.address')}</p>
                <CopyField value={address} label={t('move.pair.copyAddress')} />
            </div>

            <div className="grid gap-3">
                <div>
                    <Segmented
                        label={t('move.pair.way')}
                        value={way}
                        onChange={setWay}
                        options={[
                            { value: 'browser', label: t('move.pair.browser') },
                            { value: 'terminal', label: t('move.pair.terminal') },
                        ]}
                    />
                </div>
                {way === 'browser' ? (
                    <ol className="grid list-decimal gap-1.5 pl-5 text-sm text-muted-foreground">
                        <li>{t('move.pair.browserOne')}</li>
                        <li>{t('move.pair.browserTwo')}</li>
                        <li>{t('move.pair.browserThree')}</li>
                    </ol>
                ) : (
                    <div className="grid gap-2">
                        <p className="text-sm text-muted-foreground">{t('move.pair.terminalIntro')}</p>
                        <CopyField
                            value={`${INSTALL} --move-from ${address}`}
                            label={t('move.pair.copyCommand')}
                            multiline
                        />
                    </div>
                )}
            </div>
        </div>
    );
}

function CodeGone() {
    return <p className="text-sm text-muted-foreground">{t('move.pair.gone')}</p>;
}

function Progress({ serverMove }: { serverMove: ServerMove & { status: Exclude<MoveStatus, 'waiting'> } }) {
    const { status } = serverMove;
    const stopped = status === 'cancelled' || status === 'expired';
    const reached = (moment: string | null) => moment !== null;

    const steps: MoveStep[] = [
        {
            key: 'connected',
            title: t('move.steps.connected'),
            state: reached(serverMove.connected_at) ? 'done' : stopped ? 'failed' : 'pending',
            detail: serverMove.connected_at && (
                <Time value={serverMove.connected_at} format="minute">
                    {(time) => t('move.steps.connectedAt', { time, address: serverMove.peer_address ?? '?' })}
                </Time>
            ),
        },
        {
            key: 'standby',
            title: t('move.steps.standby'),
            state: reached(serverMove.handed_over_at)
                ? 'done'
                : status === 'connected'
                  ? 'current'
                  : stopped && reached(serverMove.connected_at)
                    ? 'failed'
                    : 'pending',
            detail: status === 'connected' && t('move.steps.standbyDetail'),
        },
        {
            key: 'handed_over',
            title: t('move.steps.handedOver'),
            state:
                status === 'completed'
                    ? 'done'
                    : status === 'handed_over'
                      ? 'current'
                      : stopped && reached(serverMove.handed_over_at)
                        ? 'failed'
                        : 'pending',
            detail: serverMove.handed_over_at && (
                <Time value={serverMove.handed_over_at} format="datetime">
                    {(time) => t('move.steps.handedOverAt', { time })}
                </Time>
            ),
        },
        {
            key: 'completed',
            title: t('move.steps.completed'),
            state: status === 'completed' ? 'done' : 'pending',
            detail:
                status === 'completed' &&
                (serverMove.new_address
                    ? t('move.steps.completedAt', { address: serverMove.new_address })
                    : t('move.steps.completedNowhere')),
        },
    ];

    return (
        <Section title={t(`move.status.${status}.title`)} description={t(`move.status.${status}.description`)}>
            <MoveSteps steps={steps} />
        </Section>
    );
}

function Cancel({ handedOver }: { handedOver: boolean }) {
    return (
        <div>
            <AlertDialog>
                <AlertDialogTrigger asChild>
                    <Button variant="outline" size="sm">
                        {t('move.cancel.button')}
                    </Button>
                </AlertDialogTrigger>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>{t('move.cancel.title')}</AlertDialogTitle>
                        <AlertDialogDescription>
                            {t(handedOver ? 'move.cancel.handedOver' : 'move.cancel.description')}
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel>{t('move.cancel.keep')}</AlertDialogCancel>
                        <AlertDialogAction onClick={() => router.delete('/settings/move', { preserveScroll: true })}>
                            {t('move.cancel.submit')}
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </div>
    );
}

// The code comes straight from the request that confirmed who is asking, and is never stored in the browser.
function Prepare({ confirmsWithCode, onPrepared }: { confirmsWithCode: boolean; onPrepared: (code: string) => void }) {
    const [open, setOpen] = useState(false);
    const [password, setPassword] = useState('');
    const [code, setCode] = useState('');
    const [errors, setErrors] = useState<{ password?: string; code?: string }>({});
    const [processing, setProcessing] = useState(false);

    async function submit(event: FormEvent) {
        event.preventDefault();
        setProcessing(true);
        setErrors({});

        try {
            // A plain request rather than an Inertia visit: the answer is the code itself, not a page.
            const response = await fetch('/settings/move', {
                method: 'POST',
                credentials: 'same-origin',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-XSRF-TOKEN': xsrfToken(),
                },
                body: JSON.stringify({ password, code: code === '' ? null : code }),
            });

            if (response.ok) {
                setOpen(false);
                onPrepared(((await response.json()) as { code: string }).code);
            } else if (response.status === 422) {
                const invalid = ((await response.json()) as { errors?: Record<string, string[]> }).errors ?? {};
                setErrors({ password: invalid.password?.[0], code: invalid.code?.[0] });
            } else {
                setErrors({ password: t(response.status === 429 ? 'move.prepare.tooMany' : 'move.prepare.failed') });
            }
        } catch {
            setErrors({ password: t('move.prepare.failed') });
        } finally {
            setProcessing(false);
        }
    }

    function toggle(next: boolean) {
        setOpen(next);

        if (!next) {
            setPassword('');
            setCode('');
            setErrors({});
        }
    }

    return (
        <Dialog open={open} onOpenChange={toggle}>
            <DialogTrigger asChild>
                <Button>
                    <Truck /> {t('move.prepare.button')}
                </Button>
            </DialogTrigger>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>{t('move.prepare.title')}</DialogTitle>
                    <DialogDescription>{t('move.prepare.confirm')}</DialogDescription>
                </DialogHeader>
                <form onSubmit={submit} className="grid gap-5">
                    <Field
                        name="password"
                        passwordManager
                        type="password"
                        label={t('move.prepare.password')}
                        value={password}
                        error={errors.password}
                        onChange={(event) => setPassword(event.target.value)}
                        autoComplete="current-password"
                        autoFocus
                        required
                    />
                    {confirmsWithCode && (
                        <Field
                            name="code"
                            passwordManager
                            label={t('move.prepare.code')}
                            hint={t('move.prepare.codeHint')}
                            value={code}
                            error={errors.code}
                            onChange={(event) => setCode(event.target.value)}
                            autoComplete="one-time-code"
                            className="font-mono"
                            required
                        />
                    )}
                    <DialogFooter>
                        <DialogClose asChild>
                            <Button type="button" variant="ghost">
                                {t('move.prepare.cancel')}
                            </Button>
                        </DialogClose>
                        <Button type="submit" disabled={processing}>
                            {t('move.prepare.submit')}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
