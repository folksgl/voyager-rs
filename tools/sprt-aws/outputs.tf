output "bucket" {
  value = aws_s3_bucket.sprt.id
}

output "region" {
  value = var.region
}

output "launch_template_id" {
  value = aws_launch_template.instance.id
}

output "subnet_ids" {
  value = aws_subnet.public[*].id
}
