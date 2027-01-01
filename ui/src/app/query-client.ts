import { QueryClient } from "@tanstack/react-query";

export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 30_000,
      retry: 1,
    },
    mutations: {
      retry: 0,
    },
  },
});

// 三个列表只各保存一份筛选条件，离开页面后仍在当前窗口内保留。
queryClient.setQueryDefaults(["list-view"], { gcTime: Infinity });
