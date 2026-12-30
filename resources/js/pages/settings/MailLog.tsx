import { Link, router } from '@inertiajs/react';
import { ChevronDown, CircleDot, MailCheck, Shapes } from 'lucide-react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { EmptyState } from '@/components/empty-state';
import { FilterMenu, inPlace } from '@/components/monitor-filters';
import { SearchInput } from '@/components/search-input';
import { Time } from '@/components/time';
import { AppLayout } from '@/layouts/app-layout';
import { SettingsLayout } from '@/layouts/settings-layout';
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
        <SettingsLayout title={t('mail.log.title')} description={t('mail.log.description')}>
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
                    <ul className="divide-y">
                        {messages.data.map((message) => (
                            <Row
                                key={message.id}
                                message={message}
                                incident={incidents[message.alert_delivery_id ?? '']}
                            />
                        ))}
                    </ul>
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
                className="flex w-full items-start gap-4 px-5 py-3 text-left transition-colors outline-none hover:bg-surface-raised/50 focus-visible:ring-[3px] focus-visible:ring-ring/50"
            >
                <span className="grid min-w-0 flex-1 gap-0.5">
                    <span className="truncate font-medium">{message.subject}</span>
                    <span className="truncate text-xs text-muted-foreground">
                        {message.recipient ?? <em>{t('mail.log.forgotten')}</em>} · {t(`mail.log.kind.${message.kind}`)}
                    </span>
                </span>
                <span className="grid shrink-0 justify-items-end gap-0.5">
                    <span className="flex items-center gap-1.5 text-xs font-medium">
                        <span className={cn('size-1.5 rounded-full', statusDots[message.status])} aria-hidden="true" />
                        {t(`mail.log.status.${message.status}`)}
                    </span>
                    <Time value={message.created_at} format="minute" className="text-xs text-muted-foreground" />
                </span>
                <ChevronDown
                    className={cn('mt-0.5 size-4 shrink-0 text-subtle transition-transform', isOpen && 'rotate-180')}
                    aria-hidden="true"
                />
            </button>
            {isOpen && (
                <div className="grid gap-3 px-5 pb-4">
                    <p className="text-muted-foreground">{t(`mail.log.meaning.${message.status}`, { provider })}</p>
                    <dl className="grid grid-cols-[minmax(0,1fr)] gap-x-5 gap-y-1 text-xs sm:grid-cols-[8rem_minmax(0,1fr)]">
                        {message.error && <Detail label={t('mail.log.details.error')}>{message.error}</Detail>}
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
