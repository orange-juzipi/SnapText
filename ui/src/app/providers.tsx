import { QueryClientProvider } from "@tanstack/react-query";
import { useEffect } from "react";
import type { ReactNode } from "react";
import { queryClient } from "@/app/query-client";
import { WorkspaceStateProvider } from "@/app/workspace-state";
import { useConfigQuery } from "@/lib/queries";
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

  useEffect(() => {
    document.documentElement.dataset.theme = configQuery.data?.ui.theme?.trim() || "system";
    document.documentElement.lang = configQuery.data?.ui.language === "en" ? "en" : "zh-CN";
  }, [configQuery.data?.ui.theme, configQuery.data?.ui.language]);

  return null;
}
