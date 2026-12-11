import type { ReactNode } from 'react';

import { useTimePreferences } from '@/hooks/use-time-preferences';
import { Toaster } from '@/components/ui/sonner';
import { useFlashToast } from '@/hooks/use-flash-toast';

/** A whole-window workspace, such as the automations canvas, which brings its own slim header. */
export function EditorLayout({ children }: { children: ReactNode }) {
    useFlashToast();
    useTimePreferences();

    return (
        <div className="flex h-dvh flex-col overflow-hidden">
            {children}
            <Toaster />
        </div>
    );
}
