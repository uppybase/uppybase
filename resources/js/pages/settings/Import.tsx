import { router, usePage } from '@inertiajs/react';
import { CircleAlert, CircleCheck, CircleMinus, Download, Upload } from 'lucide-react';
import { useEffect, useRef, useState, type ChangeEvent, type ReactNode } from 'react';

import { Section } from '@/components/section';
import { Button } from '@/components/ui/button';
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { MonitorKind } from '@/types';

/** Matches the server's limit on one file. */
const MAX_MONITORS = 500;

type Verdict = 'new' | 'exists' | 'invalid';

/** The tool that wrote the chosen file. */
type Source = 'uppybase' | 'uptime_kuma' | 'uptimerobot';

interface ChosenFile {
    source: Source;
    monitors: unknown[];
    /** The services of this application's own export; they are made after the monitors they name. */
    services?: unknown[];
}

/** What importing one entry of the file would do. */
interface Review {
    name: string | null;
    kind: MonitorKind | null;
    target: string | null;
    verdict: Verdict;
    problem: string | null;
    secrets_left_out: boolean;
    keeps_push_token: boolean;
    unknown_channels: string[];
}

/** What importing one service of the file would do. */
type ServiceReview = Pick<Review, 'name' | 'verdict' | 'problem'>;

export default function Import({ monitorCount }: { monitorCount: number }) {
    return (
        <SettingsLayout title={t('transfer.title')} description={t('transfer.description')}>
            <div className="grid gap-6">
                <Section title={t('transfer.export.title')} description={t('transfer.export.description')}>
                    <div className="flex flex-wrap items-center justify-between gap-3">
                        <p className="text-sm text-muted-foreground">
                            {monitorCount === 0
                                ? t('transfer.export.none')
                                : monitorCount === 1
                                  ? t('transfer.export.count.one')
                                  : t('transfer.export.count.other', { count: monitorCount })}
                        </p>
                        {monitorCount > 0 && (
                            <Button variant="outline" size="sm" asChild>
                                {/* A plain link, so the browser downloads the file instead of Inertia visiting it. */}
                                <a href="/settings/export" download>
                                    <Download /> {t('transfer.export.download')}
                                </a>
                            </Button>
                        )}
                    </div>
                </Section>

                <Section title={t('transfer.import.title')} description={t('transfer.import.description')}>
                    <ImportFlow />
                </Section>
            </div>
        </SettingsLayout>
    );
}

Import.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function ImportFlow() {
    const flash = usePage().flash as { importPreview?: Review[]; importServicesPreview?: ServiceReview[] } | undefined;
    const flashed = flash?.importPreview;
    const flashedServices = flash?.importServicesPreview;
    const input = useRef<HTMLInputElement>(null);
    const [chosen, setChosen] = useState<ChosenFile | null>(null);
    const [reviews, setReviews] = useState<Review[] | null>(null);
    const [services, setServices] = useState<ServiceReview[]>([]);
    const [problem, setProblem] = useState<string | null>(null);
    const [isBusy, setBusy] = useState(false);

    // Flash data is gone on the next visit, so the preview is kept here until it is used or put away.
    useEffect(() => {
        if (flashed) {
            setReviews(flashed);
            setServices(flashedServices ?? []);
        }
    }, [flashed, flashedServices]);

    function reset() {
        setChosen(null);
        setReviews(null);
        setServices([]);

        if (input.current) {
            input.current.value = '';
        }
    }

    async function choose(event: ChangeEvent<HTMLInputElement>) {
        const file = event.target.files?.[0];

        if (!file) {
            return;
        }

        reset();

        const found = monitorsIn(await file.text(), file.name);

        if (typeof found === 'string') {
            setProblem(found);

            return;
        }

        setProblem(null);
        setChosen(found);
        send('/settings/import/preview', found);
    }

    function send(url: string, file: ChosenFile, onSuccess?: () => void) {
        router.post(url, file as never, {
            preserveScroll: true,
            preserveState: true,
            onStart: () => setBusy(true),
            onFinish: () => setBusy(false),
            onSuccess,
            onError: (errors) => setProblem(Object.values(errors)[0] ?? null),
        });
    }

    const count = (verdict: Verdict) => reviews?.filter((review) => review.verdict === verdict).length ?? 0;
    const fresh = count('new');
    const countServices = (verdict: Verdict) => services.filter((service) => service.verdict === verdict).length;
    const freshServices = countServices('new');

    return (
        <div className="grid gap-4">
            <div className="flex flex-wrap items-center gap-3">
                <input
                    ref={input}
                    type="file"
                    accept="application/json,text/csv,.json,.csv"
                    className="sr-only"
                    aria-label={t('transfer.import.choose')}
                    onChange={choose}
                />
                <Button variant="outline" size="sm" disabled={isBusy} onClick={() => input.current?.click()}>
                    <Upload /> {reviews ? t('transfer.import.another') : t('transfer.import.choose')}
                </Button>
            </div>

            {problem && (
                <p role="alert" className="text-sm text-destructive">
                    {problem}
                </p>
            )}

            {reviews && chosen && (
                <>
                    <p className="text-xs text-subtle">
                        {t('transfer.import.source.label', { source: t(`transfer.import.source.${chosen.source}`) })}
                    </p>
                    <p className="text-sm font-medium" aria-live="polite">
                        {t('transfer.import.summary', {
                            new: fresh,
                            exists: count('exists'),
                            invalid: count('invalid'),
                        })}
                    </p>

                    <ul className="divide-y rounded-lg border">
                        {reviews.map((review, index) => (
                            // The file's entries keep their order, and nothing else tells two of them apart.
                            <ReviewRow key={index} review={review} />
                        ))}
                    </ul>

                    {services.length > 0 && (
                        <>
                            <h3 className="text-sm font-medium">
                                {t('transfer.import.services', {
                                    new: freshServices,
                                    exists: countServices('exists'),
                                    invalid: countServices('invalid'),
                                })}
                            </h3>
                            <ul className="divide-y rounded-lg border">
                                {services.map((service, index) => (
                                    <ServiceReviewRow key={index} review={service} />
                                ))}
                            </ul>
                        </>
                    )}

                    <div className="flex flex-wrap justify-end gap-2">
                        <Button variant="ghost" size="sm" disabled={isBusy} onClick={reset}>
                            {t('transfer.import.cancel')}
                        </Button>
                        <Button
                            size="sm"
                            disabled={isBusy || fresh + freshServices === 0}
                            onClick={() => send('/settings/import', chosen, reset)}
                        >
                            {fresh + freshServices === 0
                                ? t('transfer.import.nothing')
                                : freshServices > 0
                                  ? t('transfer.import.submit.withServices', {
                                        monitors: fresh,
                                        services: freshServices,
                                    })
                                  : fresh === 1
                                    ? t('transfer.import.submit.one')
                                    : t('transfer.import.submit.other', { count: fresh })}
                        </Button>
                    </div>
                </>
            )}
        </div>
    );
}

const verdictIcons = {
    new: { icon: CircleCheck, className: 'text-status-up' },
    exists: { icon: CircleMinus, className: 'text-subtle' },
    invalid: { icon: CircleAlert, className: 'text-status-down' },
} as const;

function ReviewRow({ review }: { review: Review }) {
    const { icon: Icon, className } = verdictIcons[review.verdict];

    return (
        <li className="flex items-start gap-3 px-4 py-3 text-sm">
            <Icon className={cn('mt-0.5 size-4 shrink-0', className)} aria-hidden="true" />
            <div className="grid min-w-0 flex-1 gap-0.5">
                <p className="flex min-w-0 flex-wrap items-baseline gap-x-2">
                    <span className={cn('truncate font-medium', review.verdict !== 'new' && 'text-muted-foreground')}>
                        {review.name ?? t('transfer.import.unnamed')}
                    </span>
                    {review.kind && (
                        <span className="truncate font-mono text-xs text-subtle">
                            {t(`monitors.kind.${review.kind}`)} {review.target}
                        </span>
                    )}
                </p>
                <p className={cn('text-muted-foreground', review.verdict === 'invalid' && 'text-status-down')}>
                    {t(`transfer.import.verdict.${review.verdict}`)}
                    {review.problem && `: ${review.problem}`}
                </p>
                {review.verdict === 'new' && review.secrets_left_out && (
                    <p className="text-xs text-muted-foreground">{t('transfer.import.secretsLeftOut')}</p>
                )}
                {review.verdict === 'new' && review.keeps_push_token && (
                    <p className="text-xs text-muted-foreground">{t('transfer.import.keepsPushToken')}</p>
                )}
                {review.verdict === 'new' && review.unknown_channels.length > 0 && (
                    <p className="text-xs text-muted-foreground">
                        {t('transfer.import.unknownChannels', { channels: review.unknown_channels.join(', ') })}
                    </p>
                )}
            </div>
        </li>
    );
}

function ServiceReviewRow({ review }: { review: ServiceReview }) {
    const { icon: Icon, className } = verdictIcons[review.verdict];

    return (
        <li className="flex items-start gap-3 px-4 py-3 text-sm">
            <Icon className={cn('mt-0.5 size-4 shrink-0', className)} aria-hidden="true" />
            <div className="grid min-w-0 flex-1 gap-0.5">
                <p className={cn('truncate font-medium', review.verdict !== 'new' && 'text-muted-foreground')}>
                    {review.name ?? t('transfer.import.unnamed')}
                </p>
                <p className={cn('text-muted-foreground', review.verdict === 'invalid' && 'text-status-down')}>
                    {t(`transfer.import.verdict.${review.verdict}`)}
                    {review.problem && `: ${review.problem}`}
                </p>
            </div>
        </li>
    );
}

/** The monitors a file holds and the tool that wrote it, or what is wrong with the file. */
function monitorsIn(text: string, fileName: string): ChosenFile | string {
    const found = fileName.toLowerCase().endsWith('.csv') ? rowsIn(text) : entriesIn(text);

    if (typeof found === 'string') {
        return found;
    }

    if (found.monitors.length === 0) {
        return t('transfer.import.noMonitors');
    }

    if (found.monitors.length > MAX_MONITORS) {
        return t('transfer.import.tooMany', { max: MAX_MONITORS });
    }

    return found;
}

/** A JSON file's monitors. Each tool keeps them under a key of its own; a bare list is taken as this application's. */
function entriesIn(text: string): ChosenFile | string {
    let parsed: unknown;

    try {
        parsed = JSON.parse(text);
    } catch {
        return t('transfer.import.notJson');
    }

    const file = (parsed ?? {}) as { monitors?: unknown; services?: unknown; monitorList?: unknown; stat?: unknown };
    const list = (value: unknown) => (Array.isArray(value) ? (value as unknown[]) : []);

    if (Array.isArray(parsed)) {
        return { source: 'uppybase', monitors: parsed };
    }

    if (file.monitorList !== undefined) {
        // Older backups hold the monitors as a map by id rather than a list.
        const monitors = Array.isArray(file.monitorList) ? file.monitorList : Object.values(file.monitorList ?? {});

        return { source: 'uptime_kuma', monitors };
    }

    const monitors = list(file.monitors);
    const isUptimeRobot = file.stat !== undefined || monitors.some((monitor) => 'friendly_name' in Object(monitor));

    return isUptimeRobot
        ? { source: 'uptimerobot', monitors }
        : { source: 'uppybase', monitors, services: list(file.services) };
}

/** The rows of UptimeRobot's bulk upload sheet, each keyed by its lowercased column headers. */
function rowsIn(text: string): ChosenFile {
    const [headers = [], ...rows] = cellsIn(text);
    const keys = headers.map((header) => header.trim().toLowerCase());

    const monitors = rows
        .filter((row) => row.some((cell) => cell.trim() !== ''))
        .map((row) => Object.fromEntries(keys.map((key, index) => [key, row[index] ?? ''])));

    return { source: 'uptimerobot', monitors };
}

/** Splits CSV text into rows of cells. A quoted cell may hold commas, line breaks and doubled quotes. */
function cellsIn(text: string): string[][] {
    // A sheet saved where the comma is the decimal mark separates its cells with semicolons.
    const delimiter = text.split(/\r?\n/, 1)[0].includes(',') ? ',' : ';';
    const rows: string[][] = [[]];
    let cell = '';
    let isQuoted = false;

    for (let index = 0; index < text.length; index++) {
        const character = text[index];
        const row = rows[rows.length - 1];

        if (isQuoted) {
            if (character === '"' && text[index + 1] === '"') {
                cell += '"';
                index++;
            } else if (character === '"') {
                isQuoted = false;
            } else {
                cell += character;
            }
        } else if (character === '"') {
            isQuoted = true;
        } else if (character === delimiter) {
            row.push(cell);
            cell = '';
        } else if (character === '\n' || character === '\r') {
            if (character === '\r' && text[index + 1] === '\n') {
                index++;
            }

            row.push(cell);
            cell = '';
            rows.push([]);
        } else {
            cell += character;
        }
    }

    rows[rows.length - 1].push(cell);

    return rows;
}
