// Stand-in for @tauri-apps/api/event in the demo build.
export type UnlistenFn = () => void;
type Handler = (e: { payload: unknown }) => void;
const handlers = new Map<string, Set<Handler>>();

export async function listen<T>(event: string, cb: (e: { payload: T }) => void): Promise<UnlistenFn> {
  const set = handlers.get(event) ?? new Set<Handler>();
  handlers.set(event, set);
  set.add(cb as Handler);
  return () => set.delete(cb as Handler);
}

export function emit(event: string, payload: unknown) {
  handlers.get(event)?.forEach((h) => h({ payload }));
}
