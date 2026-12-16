output "instance_id" {
  description = "For SSM Run Command (infra/ftps/on_host.sh) and the console."
  value       = aws_instance.ftps.id
}

output "hostname" {
  description = "The host in SSM /camstead/<env>/ftps (what cameras are given). Its A record names the running host's address, or 192.0.2.1 while it's stopped (make ftps-status)."
  value       = local.hostname
}

output "zone_id" {
  description = "The zone of the host's A record (its ondemand.conf; make ftps-ondemand)."
  value       = data.aws_route53_zone.main.zone_id
}

output "idle_stop_minutes" {
  description = "The host powers off after this many minutes without an upload (0: never)."
  value       = local.idle_minutes
}

output "security_group_id" {
  value = aws_security_group.ftps.id
}
