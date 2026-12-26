import { Link, usePage } from '@inertiajs/react';
import { ServerOff } from 'lucide-react';
import { useEffect, useState } from 'react';

import { t } from '@/lib/i18n';
import type { SharedProps } from '@/types';

/** Says on every page that this server checks nothing, so nobody takes its quiet for good news. */
export function InstallationBanner() {
    const { installation } = usePage<SharedProps>().props;
    const tookOver = useTookOver();

    if (!installation || installation.role === 'active' || tookOver) {
        return null;
    }

    const copiesFrom = installation.role === 'standby' ? webAddress(installation.copies_from) : null;

    const destination = installation.role === 'retired' ? webAddress(installation.moved_to) : null;

    return (
        <div role="status" className="border-b border-status-degraded/40 bg-status-degraded/10">
            <div className="mx-auto flex max-w-6xl items-start gap-3 px-4 py-3 text-sm sm:px-6">
                <ServerOff className="mt-0.5 size-4 shrink-0 text-status-degraded" />
                <div className="grid gap-0.5">
                    <p className="font-medium">
                        {t(`installation.${installation.role}.title`)}
                        {destination && (
                            <>
                                {' '}
                                <a href={destination} className="underline underline-offset-2">
                                    {t('installation.retired.movedTo', { address: new URL(destination).host })}
                                </a>
                            </>
                        )}
                    </p>
                    {copiesFrom ? (
                        <p className="text-muted-foreground">
                            {t('installation.standby.copy', { from: new URL(copiesFrom).host })}{' '}
                            <Link
                                href="/settings/move"
                                className="font-medium text-foreground underline underline-offset-2"
                            >
                                {t('installation.standby.takeOver')}
                            </Link>
                        </p>
                    ) : (
                        <p className="text-muted-foreground">
                            {t(`installation.${installation.role}.body`, { command: 'installation:activate' })}
                        </p>
                    )}
                </div>
            </div>
        </div>
    );
}

const TOOK_OVER = 'uppybase:took-over';

/** Tells the banner the server took over, on the page that watched it happen and holds props from before. */
export function announceTakeover() {
    window.dispatchEvent(new Event(TOOK_OVER));
}

function useTookOver() {
    const [tookOver, setTookOver] = useState(false);

    useEffect(() => {
        const listen = () => setTookOver(true);
        window.addEventListener(TOOK_OVER, listen);

        return () => window.removeEventListener(TOOK_OVER, listen);
    }, []);

    return tookOver;
}

// The address is typed on a command line, so only something a browser opens as a web page becomes a link.
function webAddress(address: string | null) {
    if (!address || !URL.canParse(address)) {
        return null;
    }

    return ['http:', 'https:'].includes(new URL(address).protocol) ? address : null;
}
