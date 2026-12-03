import { Link } from "@tanstack/react-router";
import type * as React from "react";
import { cn } from "@/lib/cn";

/** 提供主窗口的导航区域，布局由桌面或窄屏样式控制。 */
export function TabsNav({ className, ...props }: React.HTMLAttributes<HTMLElement>) {
  return <nav className={cn("rail-nav", className)} {...props} />;
}

/** 使用完整路径匹配，在收起文字的导航栏中仍保留可访问名称。 */
export function TabsLink({
  to,
  label,
  children,
}: {
  /** 点击后打开的页面路径。 */
  to: string;
  /** 页面名称，同时用作紧凑导航的提示。 */
  label: string;
  /** 标识页面的图标。 */
  children: React.ReactNode;
}) {
  return (
    <Link
      to={to}
      className="rail-link"
      activeOptions={{ exact: true, includeSearch: false }}
      aria-label={label}
      title={label}
    >
      {children}
      <span>{label}</span>
    </Link>
  );
}
