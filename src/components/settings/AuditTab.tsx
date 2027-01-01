import { useEffect, useState } from "react";
import { api } from "../../lib/api";
import { Section } from "./fields";

/** The record of what the agent did. */
export function AuditTab() {
  const [audit, setAudit] = useState("");
  useEffect(() => {
    api
      .getAuditTail(60)
      .then(setAudit)
      .catch(() => setAudit(""));
  }, []);

  return (
    <Section
      title="Journal d'audit"
      description="Chaque tool exécuté et chaque validation y sont consignés, les plus récents en bas."
    >
      <pre className="audit">{audit || "Aucune action enregistrée."}</pre>
    </Section>
  );
}
