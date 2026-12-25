import { Link, router } from '@inertiajs/react';
import { Mail, Trash2 } from 'lucide-react';
import { useState, type FormEvent, type ReactNode } from 'react';

import { EmptyState } from '@/components/empty-state';
import { SearchInput } from '@/components/search-input';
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
import { AppLayout } from '@/layouts/app-layout';
import { FormPage } from '@/layouts/form-page';
import { t } from '@/lib/i18n';
import { formatCount } from '@/lib/format';
import type { PageMailing, PageSubscriber } from '@/types';

interface Props {
    page: { id: string; name: string; subscriptions_enabled: boolean };
    subscribers: { data: PageSubscriber[]; next_page_url: string | null; prev_page_url: string | null };
    /** How many confirmed their address, whatever the search leaves. */
    count: number;
    search: string | null;
    /** The latest things sent, newest first. */
    mailings: PageMailing[];
    /** Whether email waits that a worker should have sent by now. */
    is_stuck: boolean;
}

export default function Subscribers({ page, subscribers, count, search, mailings, is_stuck }: Props) {
    const url = `/status-pages/${page.id}/subscribers`;

    return (
        <FormPage
            title={t('statusPages.subscribers.title', { name: page.name })}
            back={{ href: `/status-pages/${page.id}/edit`, label: t('statusPages.edit_.title') }}
        >
            <div className="grid gap-6">
                {!page.subscriptions_enabled && (
                    <p className="rounded-xl border bg-card px-5 py-4 text-sm text-muted-foreground">
                        {t('statusPages.subscribers.off')}
                    </p>
                )}

                {is_stuck && (
                    <p
                        role="alert"
                        className="rounded-xl border border-status-degraded/40 bg-status-degraded/10 px-5 py-4 text-sm"
                    >
                        {t('statusPages.subscribers.stuck', { command: 'queue:work --queue=default,subscribers' })}
                    </p>
                )}

                <section className="grid gap-3">
                    <div className="flex flex-wrap items-center justify-between gap-3">
                        <h2 className="text-sm font-semibold">
                            {t(count === 1 ? 'statusPages.subscribers.one' : 'statusPages.subscribers.count', {
                                count,
                            })}
                        </h2>
                        <SearchForm key={search ?? ''} url={url} value={search} />
                    </div>

                    {subscribers.data.length === 0 ? (
                        <EmptyState
                            icon={Mail}
                            tone="muted"
                            title={t(
                                search
                                    ? 'statusPages.subscribers.empty.searched'
                                    : 'statusPages.subscribers.empty.title',
                            )}
                            description={t('statusPages.subscribers.empty.description')}
                        />
                    ) : (
                        <div className="rounded-xl border bg-card">
                            <ul className="divide-y">
                                {subscribers.data.map((subscriber) => (
                                    <li key={subscriber.id} className="flex items-center gap-3 px-5 py-2.5 text-sm">
                                        <span className="min-w-0 flex-1 truncate">{subscriber.email}</span>
                                        <span className="shrink-0 text-xs text-muted-foreground">
                                            {subscriber.confirmed_at ? (
                                                <Time value={subscriber.confirmed_at} />
                                            ) : (
                                                t('statusPages.subscribers.unconfirmed')
                                            )}
                                        </span>
                                        <RemoveSubscriber url={`${url}/${subscriber.id}`} email={subscriber.email} />
                                    </li>
                                ))}
                            </ul>
                            {(subscribers.prev_page_url || subscribers.next_page_url) && (
                                <div className="flex items-center justify-between border-t px-5 py-2.5 text-xs">
                                    <PageLink href={subscribers.prev_page_url}>{t('logs.pagination.newer')}</PageLink>
                                    <PageLink href={subscribers.next_page_url}>{t('logs.pagination.older')}</PageLink>
                                </div>
                            )}
                        </div>
                    )}
                </section>

                {mailings.length > 0 && (
                    <section className="grid gap-3">
                        <h2 className="text-sm font-semibold">{t('statusPages.subscribers.mailings.title')}</h2>
                        <ul className="divide-y rounded-xl border bg-card">
                            {mailings.map((mailing) => (
                                <li key={mailing.id} className="flex flex-wrap items-center gap-x-4 gap-y-1 px-5 py-3">
                                    <div className="grid min-w-0 flex-1 gap-0.5">
                                        <p className="truncate text-sm font-medium">{mailing.subject}</p>
                                        <p className="text-xs text-muted-foreground">
                                            {t(`statusPages.subscribers.mailings.kinds.${mailing.kind}`)} ·{' '}
                                            <Time value={mailing.created_at} />
                                        </p>
                                    </div>
                                    <p className="text-xs text-muted-foreground">
                                        {t('statusPages.subscribers.mailings.sent', {
                                            sent: formatCount(mailing.sent),
                                            total: formatCount(mailing.recipients),
                                        })}
                                        {mailing.waiting > 0 &&
                                            ` · ${t('statusPages.subscribers.mailings.waiting', { count: formatCount(mailing.waiting) })}`}
                                        {mailing.failed > 0 && (
                                            <span className="text-destructive">
                                                {' · '}
                                                {t('statusPages.subscribers.mailings.failed', {
                                                    count: formatCount(mailing.failed),
                                                })}
                                            </span>
                                        )}
                                    </p>
                                </li>
                            ))}
                        </ul>
                    </section>
                )}
            </div>
        </FormPage>
    );
}

function SearchForm({ url, value }: { url: string; value: string | null }) {
    const [term, setTerm] = useState(value ?? '');

    function submit(event: FormEvent) {
        event.preventDefault();
        router.get(url, term.trim() === '' ? {} : { search: term.trim() }, { preserveScroll: true });
    }

    return (
        <form onSubmit={submit} role="search">
            <SearchInput label={t('statusPages.subscribers.search')} value={term} onChange={setTerm} maxLength={100} />
        </form>
    );
}

function RemoveSubscriber({ url, email }: { url: string; email: string }) {
    return (
        <AlertDialog>
            <AlertDialogTrigger asChild>
                <Button
                    variant="ghost"
                    size="icon-sm"
                    aria-label={t('statusPages.subscribers.remove', { email })}
                    className="text-destructive"
                >
                    <Trash2 />
                </Button>
            </AlertDialogTrigger>
            <AlertDialogContent>
                <AlertDialogHeader>
                    <AlertDialogTitle>{t('statusPages.subscribers.remove', { email })}?</AlertDialogTitle>
                    <AlertDialogDescription>{t('statusPages.subscribers.removeDescription')}</AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>{t('statusPages.cancel')}</AlertDialogCancel>
                    <AlertDialogAction onClick={() => router.delete(url, { preserveScroll: true })}>
                        {t('statusPages.subscribers.confirmRemove')}
                    </AlertDialogAction>
                </AlertDialogFooter>
            </AlertDialogContent>
        </AlertDialog>
    );
}

function PageLink({ href, children }: { href: string | null; children: ReactNode }) {
    if (!href) {
        return <span className="text-subtle/60">{children}</span>;
    }

    return (
        <Link
            href={href}
            className="font-medium text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:underline"
        >
            {children}
        </Link>
    );
}

Subscribers.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
