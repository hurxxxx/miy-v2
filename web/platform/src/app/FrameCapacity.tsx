import { useState } from "react";
import { Link } from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import { Dialog } from "@miy/ui";
import { AppMark, Button, Notice } from "../ui";

type Choice = { id: string; name: string; iconKey?: string | null; unsaved: boolean };

/** A refusal can also come from panels or other windows on this account.
 * Only this window's main tabs are offered for an explicit replacement. */
export function FrameCapacity({ name, choices, onDismiss, retry }: {
  name: string;
  choices: Choice[];
  onDismiss: () => void;
  retry: (closeId?: string) => void;
}) {
  const { t } = useTranslation("portal");
  const [managing, setManaging] = useState(false);
  const [selected, setSelected] = useState<string>();
  const chosen = choices.find(choice => choice.id === selected);
  return <>
    <Notice className="frame-limit" tone="warning" role="alert" actions={<>
      {choices.length > 0 && <Button size="sm" onClick={() => {
        setSelected(undefined);
        setManaging(true);
      }}>{t("desktop.slotTitle")}</Button>}
      <Button size="sm" variant="secondary" onClick={() => retry()}>{t("desktop.retryOpen")}</Button>
      <Link to="/settings/$section" params={{ section: "security" }}>{t("appFrame.manageSessions")}</Link>
      <Button size="sm" variant="ghost" onClick={onDismiss}>{t("common:actions.close")}</Button>
    </>}>{t("appFrame.full")}</Notice>
    <Dialog open={managing} onOpenChange={setManaging} title={t("desktop.slotTitle")}
      description={t("desktop.slotHelp", { name })} closeLabel={t("common:actions.close")}
      actions={<>
        <Button variant="secondary" onClick={() => setManaging(false)}>{t("common:actions.cancel")}</Button>
        <Button disabled={!chosen} onClick={() => chosen && retry(chosen.id)}>{t("desktop.replace")}</Button>
      </>}>
      <fieldset className="frame-choices">
        <legend>{t("desktop.selectClose")}</legend>
        {choices.map(choice => <label key={choice.id}>
          <input type="radio" name="close-frame" value={choice.id}
            checked={choice.id === selected} onChange={() => setSelected(choice.id)} />
          <AppMark size="sm" iconKey={choice.iconKey} mark={Array.from(choice.name)[0] ?? "?"} colorKey={choice.id} />
          <span>{choice.name}</span>
          {choice.unsaved && <strong>{t("appFrame.unsaved")}</strong>}
        </label>)}
      </fieldset>
    </Dialog>
  </>;
}
