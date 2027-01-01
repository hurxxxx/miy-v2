import { useUser } from "../data/session";
import { CliApproval } from "./LoginRecovery";

export function CliAuthorize() {
  return <CliApproval user={useUser()} browser />;
}

export function CliDeviceApprove() {
  return <CliApproval user={useUser()} />;
}
