import type * as Wire from '@/gen/proto/meow/analysis/v1/email_pb';
import type { Projected } from '@/lib/api/analysis-projection';
export type EmailExtractionSummary = Projected<Wire.EmailExtractionSummary>;
export type EmailAccount = Projected<Wire.EmailAccount>;
export type EmailAttachment = Projected<Wire.EmailAttachment>;
export type EmailHeader = Projected<Wire.EmailHeader>;
export type EmailMessage = Projected<Wire.EmailMessage>;
