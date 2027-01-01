import { refreshLibrary } from "@/lib/library";
import { useQueryClient } from "@tanstack/react-query";
import { createContext, useCallback, useContext, useRef, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Toast, ToastClose, ToastDescription, ToastTitle, ToastViewport } from "@/components/ui/toast";
import { publishResultSnapshot } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { labelsForLanguage } from "@/lib/labels";
import { useConfigQuery } from "@/lib/queries";
import type { PinnedResultPayload } from "@/lib/types";

type SaveFailure = {
  /** 只重试这份已确认的结果。 */
  snapshot: PinnedResultPayload;
  /** 原请求的幂等编号。 */
  requestId: string;
  /** 最近一次写入失败的原因。 */
  message: string;
};

const Writer = createContext<((snapshot: PinnedResultPayload, requestId: string) => void) | null>(null);

/** 跨路由保留失败的历史写入，每次重试只保存对应快照，不改变后来的固钉结果。 */
export function HistoryWriter({ children }: {
  /** 共享保存队列的主窗口页面。 */
  children: ReactNode;
}) {
  const queryClient = useQueryClient();
  const labels = labelsForLanguage(useConfigQuery().data?.ui.language);
  const [failed, setFailed] = useState<SaveFailure[]>([]);
  const [retrying, setRetrying] = useState(false);
  const saving = useRef(new Set<string>());

  /** 每个编号同时只允许一次写入，保留其他失败项的重试机会。 */
  const save = useCallback(async (snapshot: PinnedResultPayload, requestId: string, retry = false) => {
    if (saving.current.has(requestId)) return;
    saving.current.add(requestId);
    if (retry) setRetrying(true);
    try {
      await publishResultSnapshot(snapshot, requestId, retry);
      if (retry) setFailed((items) => items.filter((item) => item.requestId !== requestId));
      void refreshLibrary(queryClient, "history");
    } catch (error) {
      const failure = { snapshot, requestId, message: errorMessage(error) };
      setFailed((items) => [...items.filter((item) => item.requestId !== requestId), failure]);
    } finally {
      saving.current.delete(requestId);
      if (retry) setRetrying(false);
    }
  }, [queryClient]);

  const first = failed[0];
  return (
    <Writer.Provider value={save}>
      {children}
      {first && (
        <ToastViewport className="top-auto bottom-4">
          <Toast className="relative pr-10" variant="destructive">
            <ToastTitle>{labels.saveHistoryFailed}</ToastTitle>
            <ToastDescription className="line-clamp-2">{first.snapshot.source_text} · {first.message}</ToastDescription>
            <Button size="sm" className="justify-self-start" disabled={retrying} onClick={() => void save(first.snapshot, first.requestId, true)}>
              {labels.retrySave}
            </Button>
            <ToastClose disabled={retrying} aria-label={labels.cancel} onClick={() => setFailed((items) => items.slice(1))} />
          </Toast>
        </ToastViewport>
      )}
    </Writer.Provider>
  );
}

/** 工作台只在校验请求代次并接受结果后调用。 */
export function useConfirmTranslation() {
  const save = useContext(Writer);
  if (!save) throw new Error("Missing HistoryWriter");
  return save;
}
