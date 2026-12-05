import { AdminShell } from "@/components/shell/admin-shell";
import { AppProviders } from "@/providers/app-providers";

export default function AdminLayout({ children }: { children: React.ReactNode }) {
  return (
    <AppProviders>
      <AdminShell>{children}</AdminShell>
    </AppProviders>
  );
}
