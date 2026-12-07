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

/** What importing one entry of the file would do. */
interface Review {
    name: string | null;
    kind: MonitorKind | null;
    target: string | null;
    verdict: Verdict;
    problem: string | null;
    secrets_left_out: boolean;
    unknown_channels: string[];
}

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
    const flashed = (usePage().flash as { importPreview?: Review[] } | undefined)?.importPreview;
    const input = useRef<HTMLInputElement>(null);
    const [monitors, setMonitors] = useState<unknown[] | null>(null);
    const [reviews, setReviews] = useState<Review[] | null>(null);
    const [problem, setProblem] = useState<string | null>(null);
    const [isBusy, setBusy] = useState(false);

    // Flash data is gone on the next visit, so the preview is kept here until it is used or put away.
    useEffect(() => {
        if (flashed) {
            setReviews(flashed);
        }
    }, [flashed]);

    function reset() {
        setMonitors(null);
        setReviews(null);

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

        const found = monitorsIn(await file.text());

        if (typeof found === 'string') {
            setProblem(found);

            return;
        }

        setProblem(null);
        setMonitors(found);
        send('/settings/import/preview', found);
    }

    function send(url: string, entries: unknown[], onSuccess?: () => void) {
        router.post(url, { monitors: entries } as never, {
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

    return (
        <div className="grid gap-4">
            <div className="flex flex-wrap items-center gap-3">
                <input
                    ref={input}
                    type="file"
                    accept="application/json,.json"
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

            {reviews && monitors && (
                <>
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

                    <div className="flex flex-wrap justify-end gap-2">
                        <Button variant="ghost" size="sm" disabled={isBusy} onClick={reset}>
                            {t('transfer.import.cancel')}
                        </Button>
                        <Button
                            size="sm"
                            disabled={isBusy || fresh === 0}
                            onClick={() => send('/settings/import', monitors, reset)}
                        >
                            {fresh === 0
                                ? t('transfer.import.nothing')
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
                {review.verdict === 'new' && review.unknown_channels.length > 0 && (
                    <p className="text-xs text-muted-foreground">
                        {t('transfer.import.unknownChannels', { channels: review.unknown_channels.join(', ') })}
                    </p>
                )}
            </div>
        </li>
    );
}

/** The monitors a file holds, or what is wrong with the file. A bare list of monitors is taken too. */
function monitorsIn(text: string): unknown[] | string {
    let parsed: unknown;

    try {
        parsed = JSON.parse(text);
    } catch {
        return t('transfer.import.notJson');
    }

    const monitors = Array.isArray(parsed) ? parsed : (parsed as { monitors?: unknown } | null)?.monitors;

    if (!Array.isArray(monitors) || monitors.length === 0) {
        return t('transfer.import.noMonitors');
    }

    if (monitors.length > MAX_MONITORS) {
        return t('transfer.import.tooMany', { max: MAX_MONITORS });
    }

    return monitors;
}
