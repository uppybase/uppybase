import { Head, Link } from '@inertiajs/react';
import { ChevronLeft } from 'lucide-react';
import type { ReactNode } from 'react';

import { t } from '@/lib/i18n';

interface Props {
    title: string;
    back?: { href: string; label: string };
    children: ReactNode;
}

export function FormPage({ title, back = { href: '/monitors', label: t('monitors.back') }, children }: Props) {
    return (
        <div className="mx-auto max-w-2xl">
            <Head title={title} />
            <Link
                href={back.href}
                className="inline-flex items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
            >
                <ChevronLeft className="size-4" /> {back.label}
            </Link>
            <h1 className="mt-2 mb-6 text-2xl font-semibold tracking-tight">{title}</h1>
            {children}
        </div>
    );
}
