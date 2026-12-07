import { Head } from '@inertiajs/react';
import { ArrowLeft } from 'lucide-react';

import { Logo } from '@/components/logo';
import { Button } from '@/components/ui/button';
import { t } from '@/lib/i18n';

interface Props {
    error: {
        status: number;
        message: string;
    };
}

export default function Error({ error }: Props) {
    return (
        <div className="flex min-h-screen items-center justify-center px-6">
            <Head title={error.message} />

            <main className="grid justify-items-center gap-6 text-center">
                <Logo className="size-9" />
                <div className="grid gap-2">
                    <h1 className="text-xl font-semibold tracking-tight">
                        <span className="font-mono text-muted-foreground">{error.status}</span> {error.message}
                    </h1>
                    <p className="max-w-sm text-sm text-muted-foreground">
                        {t(error.status === 404 ? 'errors.missing' : 'errors.other')}
                    </p>
                </div>
                {/* A full page load: after a server error the app's state may be stale. */}
                <Button asChild variant="outline" size="sm">
                    <a href="/">
                        <ArrowLeft /> {t('errors.home')}
                    </a>
                </Button>
            </main>
        </div>
    );
}
