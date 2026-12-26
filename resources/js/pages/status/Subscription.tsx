import { Head, usePage } from '@inertiajs/react';
import { useState } from 'react';

import { Button } from '@/components/ui/button';
import { useForcedTheme } from '@/hooks/use-theme';
import { t } from '@/lib/i18n';
import type { PageTheme } from '@/types';

type State = 'unconfirmed' | 'confirmed' | 'unknown';
type Shown = State | 'cancelled';

interface Props {
    page: { name: string; theme: PageTheme };
    state: State;
    email: string | null;
}

/** Where the links in an email to a subscriber lead. Nothing happens until they press a button here. */
export default function Subscription({ page, state, email }: Props) {
    useForcedTheme(page.theme === 'auto' ? null : page.theme);

    const [shown, setShown] = useState<Shown>(state);
    const [isBusy, setIsBusy] = useState(false);
    const [error, setError] = useState<'expired' | 'failed' | null>(null);
    // `/subscription/{token}`, with or without what follows the token, below wherever the page itself is.
    const [, home, token, action] = usePage().url.match(/^(.*)\/subscription\/([^/?]+)(?:\/([^/?]+))?/) ?? [];
    // Whoever followed the unsubscribe link came for that button; to anyone else it is a way out on the side.
    const wantsOut = action === 'cancellation';

    async function post(action: 'confirmation' | 'cancellation', next: Shown) {
        setIsBusy(true);
        setError(null);

        try {
            const response = await fetch(`${home}/subscription/${token}/${action}`, {
                method: 'POST',
                headers: { Accept: 'application/json' },
            });

            if (response.ok) {
                setShown(next);
            } else {
                setError(response.status === 404 ? 'expired' : 'failed');
            }
        } catch {
            setError('failed');
        } finally {
            setIsBusy(false);
        }
    }

    return (
        <div className="flex min-h-screen items-center justify-center px-4 py-10">
            <Head title={page.name} />

            <main className="grid w-full max-w-md gap-6 rounded-xl border bg-card p-6 sm:p-8">
                <p className="text-sm font-medium wrap-anywhere text-muted-foreground">{page.name}</p>
                <div className="grid gap-2" role="status">
                    <h1 className="text-xl font-semibold tracking-tight">{t(`status.subscription.${shown}.title`)}</h1>
                    <p className="text-sm wrap-anywhere text-muted-foreground">
                        {t(`status.subscription.${shown}.description`, { email: email ?? '' })}
                    </p>
                </div>

                {error && (
                    <p role="alert" className="text-sm text-destructive">
                        {t(`status.subscription.${error}`)}
                    </p>
                )}

                <div className="flex flex-wrap items-center gap-2">
                    {shown === 'unconfirmed' && (
                        <Button disabled={isBusy} onClick={() => post('confirmation', 'confirmed')}>
                            {t('status.subscription.confirm')}
                        </Button>
                    )}
                    {(shown === 'unconfirmed' || (shown === 'confirmed' && wantsOut)) && (
                        <Button variant="outline" disabled={isBusy} onClick={() => post('cancellation', 'cancelled')}>
                            {t(
                                shown === 'confirmed'
                                    ? 'status.subscription.unsubscribe'
                                    : 'status.subscription.decline',
                            )}
                        </Button>
                    )}
                    {(shown === 'unknown' || shown === 'cancelled' || (shown === 'confirmed' && !wantsOut)) && (
                        <Button asChild variant="outline">
                            <a href={home || '/'}>{t('status.subscription.toPage')}</a>
                        </Button>
                    )}
                </div>

                {shown === 'confirmed' && !wantsOut && (
                    <button
                        type="button"
                        disabled={isBusy}
                        onClick={() => post('cancellation', 'cancelled')}
                        className="justify-self-start text-sm text-muted-foreground underline underline-offset-4 outline-none hover:text-foreground focus-visible:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:opacity-50"
                    >
                        {t('status.subscription.unsubscribe')}
                    </button>
                )}
            </main>
        </div>
    );
}
