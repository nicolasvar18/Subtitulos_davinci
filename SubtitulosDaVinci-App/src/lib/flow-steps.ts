import type { RightView } from '../stores/workspace-store';

export type FlowStepId = 'connect' | 'configure' | 'transcribe' | 'review' | 'insert' | 'export';
export type FlowStepState = 'done' | 'current' | 'upcoming';

export interface FlowStep {
    id: FlowStepId;
    state: FlowStepState;
}

/**
 * The steps from an open editor to captions on its timeline, and where the
 * user is. A file needs no editor, so its flow starts at Configure and, with
 * no editor connected, ends in an exported file.
 */
export function flowSteps({
    mode,
    connected,
    view,
    preparing,
    inserted,
}: {
    mode: 'timeline' | 'file';
    connected: boolean;
    view: RightView;
    /** The output settings are open or the captions are going in, so Review is over. */
    preparing: boolean;
    /** The open transcript was put on the timeline and not changed since. */
    inserted: boolean;
}): FlowStep[] {
    const ids: FlowStepId[] = [
        ...(mode === 'timeline' ? ['connect' as const] : []),
        'configure',
        'transcribe',
        'review',
        mode === 'timeline' || connected ? 'insert' : 'export',
    ];
    const current: FlowStepId | null =
        view === 'running' || view === 'queue' ? 'transcribe'
            : view === 'document' ? (inserted ? null : preparing ? ids[ids.length - 1] : 'review')
                : mode === 'timeline' && !connected ? 'connect'
                    : 'configure';
    const at = current === null ? ids.length : ids.indexOf(current);
    return ids.map((id, index) => ({ id, state: index < at ? 'done' : index === at ? 'current' : 'upcoming' }));
}
