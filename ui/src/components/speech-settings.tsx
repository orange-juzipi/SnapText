import { useEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button } from "@/components/ui/button";
import { Field, FieldHint, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { getSpeechQuota, speechCapabilitiesQuery } from "@/lib/cloud-speech";
import { speakText, stopSpeech } from "@/lib/speech";
import type { Labels } from "@/lib/labels";
import type { SpeechConfig } from "@/lib/types";

/** 在既有语音设置内增加来源、音色、额度和流式试听。 */
export function SpeechSettingsFields({ config, labels, onChange }: {
  /** 当前未保存或已保存的朗读偏好。 */
  config: SpeechConfig;
  /** 跟随界面语言的设置名称和试听反馈。 */
  labels: Labels;
  /** 交给设置页统一防抖保存，不增加单独的配置文件。 */
  onChange: (change: Partial<SpeechConfig>) => void;
}) {
  const cloud = config.engine === "snaptext_cloud";
  const local = config.engine === "local_openai_compatible";
  const capabilities = useQuery({ ...speechCapabilitiesQuery, enabled: cloud && config.enabled, refetchInterval: 30_000 });
  const quota = useQuery({ queryKey: ["speech-quota"], queryFn: getSpeechQuota, enabled: cloud && config.enabled, retry: false, refetchInterval: 30_000 });
  const cloudStatus = !config.enabled
    ? "off"
    : capabilities.isPending
      ? "checking"
      : capabilities.isError || !capabilities.data?.enabled
        ? "unavailable"
        : "available";
  const cloudStatusLabel = {
    off: labels.speechCloudOff,
    checking: labels.speechCloudChecking,
    unavailable: labels.speechCloudUnavailable,
    available: labels.speechCloudAvailable,
  }[cloudStatus];
  const [preview, setPreview] = useState(false);
  const [status, setStatus] = useState("");

  /** 离开设置时不遗留试听或网络请求。 */
  useEffect(() => () => stopSpeech(), []);

  /** 在点击手势内启动当前草稿音色，并显示回退及错误。 */
  async function previewVoice(language: string) {
    stopSpeech();
    setPreview(true);
    setStatus(labels.speechPreparing);
    try {
      await speakText({
        text: language === "en" ? "Welcome to SnapText. Listen as your text comes to life." : "欢迎使用 SnapText，现在可以边生成边聆听文字。",
        lang: language, config,
        onEnd: () => {
          setPreview(false);
          setStatus((current) => current === labels.speechPreparing || current === labels.speechStarted ? labels.speechPreviewEnd : current);
          if (cloud) void quota.refetch();
        },
        onError: (message) => { setPreview(false); setStatus(message ?? labels.speechPreviewFailed); },
        onNotice: setStatus,
      });
      setStatus((current) => current === labels.speechPreparing ? labels.speechStarted : current);
    } catch (error) { setPreview(false); setStatus(error instanceof Error ? error.message : labels.speechPreviewFailed); }
  }

  return <>
    <Field>
      <FieldLabel id="speech-engine-label">{labels.speechEngine}</FieldLabel>
      <Select aria-labelledby="speech-engine-label" id="speech-engine" disabled={!config.enabled} value={config.engine ?? "system"} onChange={(event) => { stopSpeech(); onChange({ engine: event.target.value as SpeechConfig["engine"] }); }}>
        <option value="system">{labels.speechSystem}</option>
        <option value="snaptext_cloud">{labels.speechCloud}</option>
        <option value="local_openai_compatible">{labels.speechLocal}</option>
      </Select>
      <FieldHint>{cloud ? labels.speechCloudHint : local ? labels.speechLocalHint : labels.speechSystemHint}</FieldHint>
    </Field>
    {cloud && <>
      <Field>
        <FieldLabel className="settings-cloud-status-label">{labels.speechCloudStatus}
          <span className="settings-cloud-status-light" data-status={cloudStatus} role="img" aria-label={cloudStatusLabel} title={cloudStatusLabel} />
        </FieldLabel>
        <FieldHint>{!config.enabled ? labels.speechQuotaOff : quota.data ? labels.speechQuota
          .replace("{remaining}", quota.data.remaining_chars_today.toLocaleString())
          .replace("{total}", quota.data.free_chars_today.toLocaleString()) : quota.isError ? labels.speechQuotaError : labels.speechQuotaLoading}</FieldHint>
      </Field>
      {[{ code: "zh_cn", label: labels.speechVoiceZh }, { code: "en", label: labels.speechVoiceEn }].map((language) => <Field key={language.code}>
        <FieldLabel id={"speech-voice-label-" + language.code}>{language.label}</FieldLabel>
        <Select aria-labelledby={"speech-voice-label-" + language.code} id={"speech-voice-" + language.code} disabled={!config.enabled || !capabilities.data} value={config.cloud_voice_by_lang?.[language.code] ?? ""} onChange={(event) => { stopSpeech(); onChange({ cloud_voice_by_lang: { ...config.cloud_voice_by_lang, [language.code]: event.target.value } }); }}>
          {!capabilities.data && <option value={config.cloud_voice_by_lang?.[language.code] ?? ""}>{config.cloud_voice_by_lang?.[language.code] ?? labels.speechVoicesLoading}</option>}
          {capabilities.data?.voices.filter((voice) => voice.language === language.code).map((voice) => <option key={voice.id} value={voice.id}>{voice.name}</option>)}
        </Select>
      </Field>)}
      <FieldHint>{labels.speechCloudNote}</FieldHint>
    </>}
    {local && <>
      <Field>
        <FieldLabel id="speech-local-endpoint-label">{labels.speechEndpoint}</FieldLabel>
        <Input aria-labelledby="speech-local-endpoint-label" autoComplete="url" disabled={!config.enabled} placeholder="http://127.0.0.1:8000/v1/audio/speech" value={config.local_ai.endpoint} onChange={(event) => onChange({ local_ai: { ...config.local_ai, endpoint: event.target.value } })} />
        <FieldHint>{labels.speechEndpointHint}</FieldHint>
      </Field>
      <Field>
        <FieldLabel id="speech-local-api-key-label">API Key</FieldLabel>
        <Input aria-labelledby="speech-local-api-key-label" autoComplete="new-password" disabled={!config.enabled} type="password" value={config.local_ai.api_key ?? ""} onChange={(event) => onChange({ local_ai: { ...config.local_ai, api_key: event.target.value || null } })} />
        <FieldHint>{labels.speechKeyHint}</FieldHint>
      </Field>
      <Field>
        <FieldLabel id="speech-local-model-label">{labels.speechModel}</FieldLabel>
        <Input aria-labelledby="speech-local-model-label" autoComplete="off" disabled={!config.enabled} placeholder="tts-1" value={config.local_ai.model} onChange={(event) => onChange({ local_ai: { ...config.local_ai, model: event.target.value } })} />
      </Field>
      <Field>
        <FieldLabel id="speech-local-voice-label">{labels.speechVoice}</FieldLabel>
        <Input aria-labelledby="speech-local-voice-label" autoComplete="off" disabled={!config.enabled} placeholder="alloy" value={config.local_ai.voice} onChange={(event) => onChange({ local_ai: { ...config.local_ai, voice: event.target.value } })} />
      </Field>
      <Field>
        <FieldLabel id="speech-local-format-label">{labels.speechFormat}</FieldLabel>
        <Select aria-labelledby="speech-local-format-label" disabled={!config.enabled} value={config.local_ai.response_format} onChange={(event) => onChange({ local_ai: { ...config.local_ai, response_format: event.target.value as "wav" | "mp3" } })}>
          <option value="wav">WAV</option>
          <option value="mp3">MP3</option>
        </Select>
      </Field>
    </>}
    <Field>
      <FieldLabel>{labels.speechPreview}</FieldLabel>
      <div className="flex flex-wrap gap-2">
        <Button type="button" variant="secondary" disabled={!config.enabled} onClick={() => void previewVoice("zh_cn")}>{labels.speechPreviewZh}</Button>
        <Button type="button" variant="secondary" disabled={!config.enabled} onClick={() => void previewVoice("en")}>{labels.speechPreviewEn}</Button>
        {preview && <Button type="button" variant="secondary" onClick={stopSpeech}>{labels.stopSpeech}</Button>}
      </div>
      <FieldHint role="status">{status}</FieldHint>
    </Field>
  </>;
}
