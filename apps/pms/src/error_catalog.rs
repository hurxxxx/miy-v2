pub fn message(code: &str) -> Option<&'static str> {
    Some(match code {
        "pms.assignee_task_list_member_required" => "Assignee must be a task list member.",
        "pms.assignees_task_list_members_required" => "Assignees must be task list members.",
        "pms.attachment_download_failed" => "Could not download the attachment.",
        "pms.attachment_not_found" => "Attachment not found.",
        "pms.attachment_proxy_url_invalid" => "Attachment download link is expired or invalid.",
        "pms.checklist_item_not_found" => "Checklist item not found.",
        "pms.closed_status_required" => "The closed status cannot be deleted.",
        "pms.closed_status_single" => "Only one closed status is allowed.",
        "pms.custom_field_not_found" => "Custom field not found.",
        "pms.custom_field_wrong_list" => "Custom field does not belong to this list.",
        "pms.duplicate_task_ids" => "Duplicate task ids are not allowed.",
        "pms.duplicate_task_list_ids" => "Duplicate task list ids are not allowed.",
        "pms.file_size_limit_exceeded" => "File size exceeds {limit_mb} MB limit.",
        "pms.folder_not_found" => "Folder not found.",
        "pms.folder_same_space_required" => "Folder must belong to the same space.",
        "pms.folder_space_missing" => "Folder space is not set.",
        "pms.followers_task_list_members_required" => "Followers must be task list members.",
        "pms.label_name_exists" => "Label name already exists in this list.",
        "pms.label_not_found" => "Label not found.",
        "pms.labels_invalid_for_list" => "One or more labels are invalid for this list.",
        "pms.member_not_found" => "Member not found.",
        "pms.milestone_not_found" => "Milestone not found.",
        "pms.milestone_wrong_list" => "Milestone does not belong to this list.",
        "pms.no_matching_tasks" => "No matching tasks found.",
        "pms.notification_not_found" => "Notification not found.",
        "pms.parent_task_not_found" => "Parent task not found.",
        "pms.parent_task_same_list_required" => "Parent task must belong to the same list.",
        "pms.principal_user_mismatch" => "PMS principal user mismatch.",
        "pms.principal_workspace_mismatch" => "PMS principal workspace mismatch.",
        "pms.space_access_required" => "Space access required.",
        "pms.space_not_found" => "Space not found.",
        "pms.space_owner_admin_manage_required" => {
            "Only the space owner can manage owners or admins."
        }
        "pms.space_owner_admin_required" => "Space owner/admin access required.",
        "pms.space_owner_must_remain" => "At least one owner must remain in the space.",
        "pms.space_owner_required" => "Space owner access required.",
        "pms.space_viewer_modify_denied" => "Viewer role cannot modify space data.",
        "pms.status_in_use" => "Cannot delete status: {count} task(s) are using it.",
        "pms.status_inherit_requires_space" => "Lists without a Space cannot inherit statuses.",
        "pms.status_mode_incompatible" => {
            "Some task statuses are not available in the Space workflow: {statuses}"
        }
        "pms.status_name_exists" => "Status with this name already exists.",
        "pms.status_not_found" => "Status not found.",
        "pms.task_access_required" => "You do not have access to this task.",
        "pms.task_cannot_be_own_parent" => "Task cannot be its own parent.",
        "pms.task_date_range_invalid" => "Task start date cannot be after its due date.",
        "pms.task_list_access_required" => "TaskList access required.",
        "pms.task_list_archive_before_delete" => {
            "Archive the task list before permanently deleting it."
        }
        "pms.task_list_archived_read_only" => {
            "Archived task lists cannot be modified. Restore the list first."
        }
        "pms.task_list_not_found" => "TaskList not found.",
        "pms.task_list_owner_admin_required" => "TaskList owner/admin access required.",
        "pms.task_list_space_missing" => "Task list space is not set.",
        "pms.task_list_viewer_modify_denied" => "Viewer role cannot modify task list data.",
        "pms.task_not_found" => "Task not found.",
        "pms.task_parent_cycle" => "Task parent relationship cannot contain a cycle.",
        "pms.template_not_found" => "Template not found.",
        "pms.update_mutable_field_required" => {
            "PMS task updates must provide at least one mutable field."
        }
        "pms.user_already_space_member" => "User is already a space member.",
        "pms.user_already_task_list_member" => "User is already a task list member.",
        "pms.workspace_context_unavailable" => "PMS workspace context is not available.",
        "pms.write_user_principal_required" => "PMS write operations require a user principal.",
        "auth.user_not_found" => "User not found.",
        "platform.app_access_required" => "Access to this application is required.",
        "validation.request_invalid" => "Request validation failed.",
        _ => return None,
    })
}
