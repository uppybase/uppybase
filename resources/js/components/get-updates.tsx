import { Bell, MailCheck, Rss } from 'lucide-react';
import { useState, type FormEvent } from 'react';

import { Field } from '@/components/field';
import { Button } from '@/components/ui/button';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { t } from '@/lib/i18n';

/** How a visitor of a status page stays up to date: by email when the page takes subscribers, and always by RSS. */
export function GetUpdates({ address, canSubscribe }: { address: string; canSubscribe: boolean }) {
    const feed = `${address}/feed.xml`;

    if (!canSubscribe) {
        return (
            <Button asChild variant="outline" size="sm">
                <a href={feed}>
                    <Rss /> {t('status.feed')}
                </a>
            </Button>
        );
    }

    return (
        <Popover>
            <PopoverTrigger asChild>
                <Button variant="outline" size="sm">
                    <Bell /> {t('status.subscribe.button')}
                </Button>
            </PopoverTrigger>
            <PopoverContent align="end" collisionPadding={16} className="grid w-80 max-w-[calc(100vw-2rem)] gap-4 p-4">
                <SubscribeForm url={`${address}/subscribers`} />
                <a
                    href={feed}
                    className="flex items-center gap-1.5 border-t pt-3 text-sm text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:underline"
                >
                    <Rss className="size-3.5" /> {t('status.subscribe.feed')}
                </a>
            </PopoverContent>
        </Popover>
    );
}

type Outcome = 'idle' | 'sending' | 'sent' | 'invalid' | 'too_many' | 'failed';

const outcomes: Record<number, Outcome> = { 422: 'invalid', 429: 'too_many' };

function SubscribeForm({ url }: { url: string }) {
    const [outcome, setOutcome] = useState<Outcome>('idle');

    async function submit(event: FormEvent<HTMLFormElement>) {
        event.preventDefault();
        const fields = new FormData(event.currentTarget);
        setOutcome('sending');

        try {
            const response = await fetch(url, {
                method: 'POST',
                headers: { Accept: 'application/json', 'Content-Type': 'application/json' },
                body: JSON.stringify(Object.fromEntries(fields)),
            });

            setOutcome(response.ok ? 'sent' : (outcomes[response.status] ?? 'failed'));
        } catch {
            setOutcome('failed');
        }
    }

    if (outcome === 'sent') {
        return (
            <div role="status" className="flex items-start gap-3">
                <MailCheck className="mt-0.5 size-5 shrink-0 text-brand" />
                <div className="grid gap-1">
                    <p className="text-sm font-medium">{t('status.subscribe.sent')}</p>
                    <p className="text-sm text-muted-foreground">{t('status.subscribe.sentHint')}</p>
                </div>
            </div>
        );
    }

    return (
        <form onSubmit={submit} className="grid gap-3">
            <Field
                name="email"
                type="email"
                label={t('status.subscribe.email')}
                hint={t('status.subscribe.hint')}
                error={
                    outcome === 'invalid' || outcome === 'too_many' || outcome === 'failed'
                        ? t(`status.subscribe.${outcome}`)
                        : undefined
                }
                autoComplete="email"
                className="bg-surface dark:bg-input/30"
                maxLength={255}
                required
            />
            {/* Out of sight and out of the tab order: only a script fills this in. */}
            <div aria-hidden="true" className="absolute -left-[9999px]">
                <input name="website" type="text" tabIndex={-1} autoComplete="off" />
            </div>
            <Button type="submit" size="sm" disabled={outcome === 'sending'}>
                {t('status.subscribe.submit')}
            </Button>
        </form>
    );
}
