output "instance_name" {
  description = "The Lightsail instance (infra/ftps-lightsail/on_host.sh finds it by its static IP)."
  value       = aws_lightsail_instance.ftps.name
}

output "public_ip" {
  description = "The static IP: the A record and FTPS_PASSIVE_IP."
  value       = aws_lightsail_static_ip.ftps.ip_address
}

output "hostname" {
  description = "The host in SSM /camstead/<env>/ftps (what cameras are given)."
  value       = local.hostname
}

output "ssh_cidrs" {
  description = "Who may reach port 22."
  value       = var.ssh_cidrs
}
