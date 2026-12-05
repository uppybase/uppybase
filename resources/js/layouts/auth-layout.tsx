import type { ReactNode } from 'react';

import { Wordmark } from '@/components/logo';
import { ThemeToggle } from '@/components/theme-toggle';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Toaster } from '@/components/ui/sonner';
import { useFlashToast } from '@/hooks/use-flash-toast';
import { cn } from '@/lib/utils';

interface Props {
    title: string;
    description: string;
    /** Room for a full settings form, rather than a few fields. */
    wide?: boolean;
    children: ReactNode;
}

export function AuthLayout({ title, description, wide = false, children }: Props) {
    useFlashToast();

    return (
        <div className="relative flex min-h-screen flex-col items-center justify-center gap-8 px-4 py-12">
            <div
                aria-hidden="true"
                className="pointer-events-none absolute inset-x-0 top-0 h-96 bg-[radial-gradient(60%_100%_at_50%_0%,var(--brand-soft),transparent)]"
            />
            <div className="absolute top-4 right-4">
                <ThemeToggle />
            </div>

            <Wordmark className="relative text-xl" />

            <Card className={cn('relative w-full', wide ? 'max-w-2xl' : 'max-w-sm')}>
                <CardHeader>
                    <CardTitle className="text-lg">{title}</CardTitle>
                    <CardDescription>{description}</CardDescription>
                </CardHeader>
                <CardContent>{children}</CardContent>
            </Card>
            <Toaster />
        </div>
    );
}
