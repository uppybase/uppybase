import { Link, router } from '@inertiajs/react';
import { ChevronDown, CircleDot, MailCheck, Shapes } from 'lucide-react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { EmptyState } from '@/components/empty-state';
import { FilterMenu, inPlace } from '@/components/monitor-filters';
import { SearchInput } from '@/components/search-input';
import { Time } from '@/components/time';
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';
import { byDay, dayLabel } from '@/lib/days';
import { formatDay } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';

const statusDots = {
    sending: 'bg-subtle/50',
    retrying: 'bg-status-degraded',
    failed: 'bg-status-down',
    suppressed: 'bg-status-down',
    sent: 'bg-subtle/50',
    delayed: 'bg-status-degraded',
    delivered: 'bg-status-up',
    bounced: 'bg-status-down',
    complained: 'bg-status-down',
} as const;

const columns =
    'grid grid-cols-[minmax(0,1fr)_auto] items-baseline gap-x-5 lg:grid-cols-[5.5rem_8rem_minmax(0,1fr)_minmax(0,13rem)_1rem]';

const kinds = [
    'alert',
    'page_news',
    'subscription_confirmation',
    'password_reset',
    'invitation',
    'admin_notice',
    'test',
] as const;

type Status = keyof typeof statusDots;
type Kind = (typeof kinds)[number];

interface MailMessage {
    id: string;
    kind: Kind;
    provider: 'smtp' | 'resend' | 'postmark' | 'mailersend' | 'mailgun' | 'shipmail' | 'log';
    provider_id: string | null;
    /** Gone once a subscriber left. */
    recipient: string | null;
    subject: string;
    status: Status;
    error: string | null;
    attempts: number;
    alert_delivery_id: string | null;
    created_at: string;
    last_attempt_at: string;
    sent_at: string | null;
    delivered_at: string | null;
    failed_at: string | null;
}

interface Filters {
    status: Status | null;
    kind: Kind | null;
    search: string | null;
}

interface Props extends Filters {
    messages: { data: MailMessage[]; next_page_url: string | null; prev_page_url: string | null };
    /** Incidents by the alert delivery that was about them. */
    incidents: Record<string, string>;
    retention_days: number;
}

function hrefWith(filters: Filters): string {
    const params = new URLSearchParams();

    for (const key of ['status', 'kind', 'search'] as const) {
        const value = filters[key];

        if (value) {
            params.set(key, value);
        }
    }

    return params.size === 0 ? '/settings/mail-log' : `/settings/mail-log?${params.toString()}`;
}

export default function MailLog({ messages, incidents, status, kind, search, retention_days }: Props) {
    const active: Filters = { status, kind, search };
    const isFiltered = Boolean(status || kind || search);

    return (
        <SettingsLayout title={t('mail.log.title')} description={t('mail.log.description')} isWide>
            <nav aria-label={t('mail.log.filters.label')} className="flex flex-wrap items-center gap-1.5">
                <FilterMenu
                    icon={CircleDot}
                    label={t('mail.log.filters.status')}
                    allLabel={t('mail.log.filters.allStatuses')}
                    options={(Object.keys(statusDots) as Status[]).map((value) => ({
                        value,
                        label: t(`mail.log.status.${value}`),
                    }))}
                    value={status}
                    hrefFor={(next) => hrefWith({ ...active, status: next as Status | null })}
                />
                <FilterMenu
                    icon={Shapes}
                    label={t('mail.log.filters.kind')}
                    allLabel={t('mail.log.filters.allKinds')}
                    options={kinds.map((value) => ({ value, label: t(`mail.log.kind.${value}`) }))}
                    value={kind}
                    hrefFor={(next) => hrefWith({ ...active, kind: next as Kind | null })}
                />
                <SearchField
                    key={search ?? ''}
                    value={search}
                    hrefFor={(next) => hrefWith({ ...active, search: next })}
                />
                {isFiltered && (
                    <Link
                        href="/settings/mail-log"
                        className="ml-1 rounded-sm text-xs text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    >
                        {t('mail.log.filters.clear')}
                    </Link>
                )}
            </nav>

            {messages.data.length === 0 ? (
                <EmptyState
                    icon={MailCheck}
                    tone="muted"
                    title={t('mail.log.empty.title')}
                    description={t(isFiltered ? 'mail.log.empty.filtered' : 'mail.log.empty.description')}
                />
            ) : (
                <div className="rounded-xl border bg-card">
                    <div
                        aria-hidden="true"
                        className={`${columns} border-b px-5 py-2.5 text-xs font-medium tracking-wide text-subtle uppercase max-lg:hidden`}
                    >
                        <span>{t('mail.log.columns.time')}</span>
                        <span>{t('mail.log.columns.status')}</span>
                        <span>{t('mail.log.columns.email')}</span>
                        <span>{t('mail.log.columns.recipient')}</span>
                    </div>
                    {byDay(messages.data).map(([day, dayMessages]) => (
                        <section
                            key={day}
                            aria-label={formatDay(dayMessages[0].created_at)}
                            className="not-first-of-type:border-t"
                        >
                            <h2 className="border-b bg-surface-raised px-5 py-1.5 text-xs font-medium text-muted-foreground max-lg:[section:first-of-type>&]:rounded-t-xl">
                                {dayLabel(dayMessages[0].created_at)}
                            </h2>
                            <ul className="divide-y">
                                {dayMessages.map((message) => (
                                    <Row
                                        key={message.id}
                                        message={message}
                                        incident={incidents[message.alert_delivery_id ?? '']}
                                    />
                                ))}
                            </ul>
                        </section>
                    ))}
                    {(messages.prev_page_url || messages.next_page_url) && (
                        <div className="flex items-center justify-between border-t px-5 py-2.5 text-xs">
                            <PageLink href={messages.prev_page_url}>{t('mail.log.newer')}</PageLink>
                            <PageLink href={messages.next_page_url}>{t('mail.log.older')}</PageLink>
                        </div>
                    )}
                </div>
            )}

            <p className="text-xs text-subtle">{t('mail.log.retention', { days: retention_days })}</p>
        </SettingsLayout>
    );
}

function Row({ message, incident }: { message: MailMessage; incident?: string }) {
    const [isOpen, setIsOpen] = useState(false);
    const provider = t(`mail.provider.${message.provider}`);

    return (
        <li className="text-sm">
            <button
                type="button"
                aria-expanded={isOpen}
                onClick={() => setIsOpen(!isOpen)}
                className={cn(
                    columns,
                    'relative w-full gap-y-1 px-5 py-2.5 text-left transition-colors outline-none hover:bg-surface-raised/50 focus-visible:ring-[3px] focus-visible:ring-ring/50',
                    isOpen && 'bg-surface-raised/40',
                )}
            >
                <Time
                    value={message.created_at}
                    format="clock"
                    className="font-mono text-xs whitespace-nowrap text-muted-foreground max-lg:order-4"
                />
                <span className="flex items-center gap-2 text-xs font-medium max-lg:order-3">
                    <span
                        className={cn('size-1.5 shrink-0 rounded-full', statusDots[message.status])}
                        aria-hidden="true"
                    />
                    {t(`mail.log.status.${message.status}`)}
                </span>
                <span className="grid min-w-0 gap-0.5 max-lg:order-1 max-lg:col-span-2 max-lg:pr-8">
                    <span className="truncate font-medium">{message.subject}</span>
                    {message.error && (
                        <span
                            className={cn(
                                'truncate text-xs',
                                message.failed_at ? 'text-status-down' : 'text-muted-foreground',
                            )}
                        >
                            {message.error}
                        </span>
                    )}
                </span>
                <span className="truncate text-muted-foreground max-lg:order-2 max-lg:col-span-2 max-lg:text-xs">
                    {message.recipient ?? <em>{t('mail.log.forgotten')}</em>}
                </span>
                <ChevronDown
                    className={cn(
                        'size-4 self-center text-subtle transition-transform max-lg:absolute max-lg:top-3 max-lg:right-5',
                        isOpen && 'rotate-180',
                    )}
                    aria-hidden="true"
                />
            </button>
            {isOpen && (
                <div className="grid gap-3 bg-surface-raised/40 px-5 pt-1 pb-4 lg:pl-[17.25rem]">
                    <p className="text-muted-foreground">{t(`mail.log.meaning.${message.status}`, { provider })}</p>
                    <dl className="grid grid-cols-[minmax(0,1fr)] gap-x-5 gap-y-1 text-xs sm:grid-cols-[8rem_minmax(0,1fr)]">
                        {message.error && <Detail label={t('mail.log.details.error')}>{message.error}</Detail>}
                        <Detail label={t('mail.log.details.kind')}>{t(`mail.log.kind.${message.kind}`)}</Detail>
                        <Detail label={t('mail.log.details.provider')}>{provider}</Detail>
                        <Moment label={t('mail.log.details.created')} value={message.created_at} />
                        {message.attempts > 1 && (
                            <>
                                <Moment label={t('mail.log.details.lastAttempt')} value={message.last_attempt_at} />
                                <Detail label={t('mail.log.details.attempts')}>{message.attempts}</Detail>
                            </>
                        )}
                        <Moment label={t('mail.log.details.sent')} value={message.sent_at} />
                        <Moment label={t('mail.log.details.delivered')} value={message.delivered_at} />
                        <Moment label={t('mail.log.details.failed')} value={message.failed_at} />
                        {message.provider_id && (
                            <Detail label={t('mail.log.details.providerId')}>
                                <span className="font-mono">{message.provider_id}</span>
                            </Detail>
                        )}
                        <Detail label={t('mail.log.details.reference')}>
                            <span className="font-mono">{message.id}</span>
                        </Detail>
                    </dl>
                    {incident && (
                        <Link
                            href={`/incidents/${incident}`}
                            className="justify-self-start text-xs font-medium text-brand hover:underline"
                        >
                            {t('mail.log.details.incident')}
                        </Link>
                    )}
                </div>
            )}
        </li>
    );
}

function Detail({ label, children }: { label: string; children: ReactNode }) {
    return (
        <>
            <dt className="text-subtle">{label}</dt>
            <dd className="min-w-0 wrap-anywhere text-muted-foreground max-sm:mb-1">{children}</dd>
        </>
    );
}

function Moment({ label, value }: { label: string; value: string | null }) {
    return (
        value && (
            <Detail label={label}>
                <Time value={value} />
            </Detail>
        )
    );
}

function SearchField({ value, hrefFor }: { value: string | null; hrefFor: (value: string | null) => string }) {
    const [term, setTerm] = useState(value ?? '');

    const submit = (event: FormEvent) => {
        event.preventDefault();
        router.visit(hrefFor(term.trim() === '' ? null : term.trim()), inPlace);
    };

    return (
        <form onSubmit={submit} role="search">
            <SearchInput label={t('mail.log.filters.search')} value={term} onChange={setTerm} maxLength={255} />
        </form>
    );
}

function PageLink({ href, children }: { href: string | null; children: ReactNode }) {
    if (!href) {
        return <span className="text-subtle/60">{children}</span>;
    }

    return (
        <Link
            href={href}
            preserveState
            className="font-medium text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:underline"
        >
            {children}
        </Link>
    );
}

MailLog.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
