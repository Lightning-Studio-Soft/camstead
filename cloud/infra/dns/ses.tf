# Sign-in codes come from no-reply@<domain> (template.yaml MailFrom,
# SesIdentityDomain). Easy DKIM signs them with the domain, which also
# satisfies DMARC. Production access (leaving the SES sandbox) is per
# account, and this one already has it.
resource "aws_sesv2_email_identity" "domain" {
  email_identity = var.domain
}

resource "aws_route53_record" "dkim" {
  count = 3

  zone_id = aws_route53_zone.main.zone_id
  name    = "${aws_sesv2_email_identity.domain.dkim_signing_attributes[0].tokens[count.index]}._domainkey.${var.domain}"
  type    = "CNAME"
  ttl     = 1800
  records = ["${aws_sesv2_email_identity.domain.dkim_signing_attributes[0].tokens[count.index]}.dkim.amazonses.com"]
}

# Monitoring only for now (mailbox providers want a DMARC record from anyone
# sending at volume); tighten once SES has been sending for a while.
resource "aws_route53_record" "dmarc" {
  zone_id = aws_route53_zone.main.zone_id
  name    = "_dmarc.${var.domain}"
  type    = "TXT"
  ttl     = 3600
  records = ["v=DMARC1; p=none;"]
}

# SPF: SES may send for the domain. The apex has one TXT
# record set: add any other apex TXT values (site verifications) here too.
resource "aws_route53_record" "apex_txt" {
  zone_id = aws_route53_zone.main.zone_id
  name    = var.domain
  type    = "TXT"
  ttl     = 3600
  records = ["v=spf1 include:amazonses.com ~all"]
}
