import { QueryClientProvider } from "@tanstack/react-query";
import { useEffect } from "react";
import type { ReactNode } from "react";
import { queryClient } from "@/app/query-client";
import { WorkspaceStateProvider } from "@/app/workspace-state";
import { events } from "@/lib/api";
import { queryKeys, useConfigQuery } from "@/lib/queries";
import { currentWindowKind, tauriListen } from "@/lib/tauri";
import { TooltipProvider } from "@/components/ui/tooltip";

/** 为各窗口提供共享配置、工作台状态与提示层。 */
export function AppProviders({ children }: {
  /** 当前窗口的路由或独立视图。 */
  children: ReactNode;
}) {
  return (
    <QueryClientProvider client={queryClient}>
      <ThemeSync />
      <TooltipProvider delayDuration={250}>
        <WorkspaceStateProvider>{children}</WorkspaceStateProvider>
      </TooltipProvider>
    </QueryClientProvider>
  );
}

/** 同步原生配置的主题与文档语言，供控件及读屏工具使用。 */
function ThemeSync() {
  const configQuery = useConfigQuery();

  // 主窗口由保存操作维护乐观缓存，独立窗口订阅保存成功后的变更。
  useEffect(() => {
    if (currentWindowKind() === "main") return;
    let disposed = false;
    let unlisten: (() => void) | undefined;

    /** 放弃尚未完成的旧配置读取，避免启动期间的变更被旧响应覆盖。 */
    async function refreshConfig() {
      if (disposed) return;
      const filter = { queryKey: queryKeys.config, exact: true };
      await queryClient.cancelQueries(filter);
      if (!disposed) await queryClient.invalidateQueries(filter);
    }

    void tauriListen(events.configChanged, refreshConfig).then((cleanup) => {
      if (disposed) {
        cleanup();
        return;
      }
      unlisten = cleanup;
      // 首次读取和监听器注册之间也可能有保存操作。
      return refreshConfig();
    }).catch((error) => {
      if (!disposed) console.warn("Failed to synchronize window settings", error);
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    document.documentElement.dataset.theme = configQuery.data?.ui.theme?.trim() || "system";
    document.documentElement.lang = configQuery.data?.ui.language === "en" ? "en" : "zh-CN";
  }, [configQuery.data?.ui.theme, configQuery.data?.ui.language]);

  return null;
}
