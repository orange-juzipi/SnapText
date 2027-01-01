import { useMutation, useQueryClient } from "@tanstack/react-query";
import { RefreshCw, Star, Volume2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useWorkspaceState } from "@/app/workspace-state";
import { Button } from "@/components/ui/button";
import { setFavorite } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { labelsForLanguage } from "@/lib/labels";
import { favoriteSnapshot, refreshLibrary } from "@/lib/library";
import { useConfigQuery } from "@/lib/queries";
import { isSpeechSupported, speakText, stopSpeech } from "@/lib/speech";
import type { PinnedResultPayload } from "@/lib/types";

/** 星标只提交用户所见版本的目标状态，保留请求期间的快照。 */
export function FavoriteButton({ item, selected, onRetryFavorite, onError }: {
  /** 点击时的完整原文或翻译快照。 */
  item: PinnedResultPayload;
  /** 批量查询返回的当前状态，加载期间禁用操作。 */
  selected?: boolean;
  /** 状态查询失败时重新读取当前整批星标。 */
  onRetryFavorite?: () => void;
  /** 独立窗口可用自己的错误提示。 */
  onError?: (message: string) => void;
}) {
  const labels = labelsForLanguage(useConfigQuery().data?.ui.language);
  const workspace = useWorkspaceState();
  const client = useQueryClient();
  const mutation = useMutation({
    mutationFn: setFavoriteSnapshot,
    onSuccess: () => refreshLibrary(client, "favorites"),
    onError: (error) => (onError ?? workspace.showError)(errorMessage(error)),
  });
  if (onRetryFavorite) {
    return (
      <Button type="button" variant="ghost" size="icon" className="favorite-action"
        aria-label={labels.retryFavoriteState} title={labels.retryFavoriteState} onClick={() => onRetryFavorite()}>
        <RefreshCw size={15} aria-hidden="true" />
      </Button>
    );
  }
  const label = item.translated_text
    ? selected ? labels.removeTranslation : labels.favoriteTranslation
    : selected ? labels.removeOriginal : labels.favoriteSource;
  return (
    <Button type="button" variant="ghost" size="icon" className="favorite-action"
      aria-label={label} title={label} aria-pressed={selected}
      disabled={selected === undefined || mutation.isPending}
      onClick={() => mutation.mutate({ item, favorite: !selected })}>
      <Star size={16} fill={selected ? "currentColor" : "none"} aria-hidden="true" />
    </Button>
  );
}

/** 每次调用都使用点击时的参数，重渲染不会改变异步写入的内容。 */
function setFavoriteSnapshot({ item, favorite }: {
  /** 当前快照。 */
  item: PinnedResultPayload;
  /** 需要写入的状态。 */
  favorite: boolean;
}) {
  return setFavorite(favoriteSnapshot(item), favorite);
}

/** 收藏和生词共用朗读入口，优先播放词典音频并支持再次点击停止。 */
export function ListenButton({ text, lang, label, audioUrl }: {
  /** 完整待朗读内容。 */
  text: string;
  /** 原文、译文或词条的实际语言。 */
  lang: string;
  /** 可访问名称。 */
  label: string;
  /** 可选词典真人发音。 */
  audioUrl?: string | null;
}) {
  const { data: config } = useConfigQuery();
  const { showError } = useWorkspaceState();
  const labels = labelsForLanguage(config?.ui.language);
  const [playing, setPlaying] = useState(false);
  const ownsAudio = useRef(false);

  /** 切换记录或离开列表时仅停止当前按钮启动的播放。 */
  useEffect(() => () => {
    if (ownsAudio.current) stopSpeech();
  }, [text, lang, audioUrl]);

  /** 播放失败和主动中止都释放按钮的选中状态。 */
  function finish() {
    ownsAudio.current = false;
    setPlaying(false);
  }

  /** 交给已有的音频与合成回退逻辑处理。 */
  function toggle() {
    if (playing) {
      stopSpeech();
      return;
    }
    ownsAudio.current = true;
    setPlaying(true);
    void speakText({
      text, lang, audioUrl: audioUrl ?? undefined, config: config?.speech, onEnd: finish,
      onError: (message) => { finish(); if (message) showError(message); },
    }).catch((error) => {
      if (ownsAudio.current) showError(errorMessage(error));
      finish();
    });
  }

  if (!config || !isSpeechSupported(config.speech)) return null;
  const title = playing ? labels.stopSpeech : label;
  return (
    <Button variant="ghost" size="icon" title={title} aria-label={title} aria-pressed={playing} onClick={toggle}>
      <Volume2 size={14} aria-hidden="true" />
    </Button>
  );
}
