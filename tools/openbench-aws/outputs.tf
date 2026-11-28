output "region" {
  value = var.region
}

output "bucket" {
  value = aws_s3_bucket.ob.id
}

output "server_id" {
  value = aws_instance.server.id
}

output "server_private_ip" {
  value = aws_instance.server.private_ip
}

output "asg" {
  value = aws_autoscaling_group.workers.name
}

output "params" {
  value = local.params
}
