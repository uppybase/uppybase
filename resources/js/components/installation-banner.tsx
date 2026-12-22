import { usePage } from '@inertiajs/react';
import { ServerOff } from 'lucide-react';

import { t } from '@/lib/i18n';
import type { SharedProps } from '@/types';

/** Says on every page that this server checks nothing, so nobody takes its quiet for good news. */
export function InstallationBanner() {
    const { installation } = usePage<SharedProps>().props;

    if (!installation || installation.role === 'active') {
        return null;
    }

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
                    <p className="text-muted-foreground">
                        {t(`installation.${installation.role}.body`, { command: 'installation:activate' })}
                    </p>
                </div>
            </div>
        </div>
    );
}

// The address is typed on a command line, so only something a browser opens as a web page becomes a link.
function webAddress(address: string | null) {
    if (!address || !URL.canParse(address)) {
        return null;
    }

    return ['http:', 'https:'].includes(new URL(address).protocol) ? address : null;
}
