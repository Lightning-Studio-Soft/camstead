# Adds the NotificationService app extension (ios/NotificationService) to
# Runner.xcodeproj. Run once on the Mac with CocoaPods' xcodeproj gem:
#   GEM_HOME=/opt/homebrew/Cellar/cocoapods/1.17.0/libexec \
#     ruby tool/add_notification_service.rb
require 'xcodeproj'

NAME = 'NotificationService'
path = File.expand_path('../ios/Runner.xcodeproj', __dir__)
project = Xcodeproj::Project.open(path)
abort "#{NAME} is already there" if project.targets.any? { |t| t.name == NAME }
runner = project.targets.find { |t| t.name == 'Runner' }

target = project.new_target(:app_extension, NAME, :ios, '15.0', nil, :swift)
# Swift links Foundation itself; xcodeproj would pin it to one SDK's path.
target.frameworks_build_phase.files.to_a.each do |file|
  ref = file.file_ref
  file.remove_from_project
  ref.remove_from_project
end
frameworks = project.main_group.children.find { |g| g.display_name == 'Frameworks' }
frameworks&.remove_from_project if frameworks&.recursive_children&.none? { |c| c.is_a?(Xcodeproj::Project::Object::PBXFileReference) }
group = project.main_group.new_group(NAME, NAME)
%w[NotificationService.swift PushAlert.swift PushShare.swift].each do |f|
  target.add_file_references([group.new_reference(f)])
end
group.new_reference('Info.plist')
group.new_reference("#{NAME}.entitlements")

xcconfigs = project.files.select { |f| f.path =~ %r{Flutter/(Debug|Release)\.xcconfig\z} }
target.build_configurations.each do |config|
  release = config.name != 'Debug'
  config.base_configuration_reference =
    xcconfigs.find { |f| f.path.end_with?(release ? 'Release.xcconfig' : 'Debug.xcconfig') }
  s = config.build_settings
  s['PRODUCT_BUNDLE_IDENTIFIER'] = 'com.mycamstead.app.NotificationService'
  s['PRODUCT_NAME'] = '$(TARGET_NAME)'
  s['INFOPLIST_FILE'] = "#{NAME}/Info.plist"
  s['GENERATE_INFOPLIST_FILE'] = 'NO'
  s['CODE_SIGN_ENTITLEMENTS'] = "#{NAME}/#{NAME}.entitlements"
  s['CODE_SIGN_STYLE'] = 'Automatic'
  s['DEVELOPMENT_TEAM'] = '365XF65394'
  s['IPHONEOS_DEPLOYMENT_TARGET'] = '15.0'
  s['SWIFT_VERSION'] = '5.0'
  s['TARGETED_DEVICE_FAMILY'] = '1,2'
  s['SKIP_INSTALL'] = 'YES'
  s['LD_RUNPATH_SEARCH_PATHS'] =
    ['$(inherited)', '@executable_path/Frameworks', '@executable_path/../../Frameworks']
end

runner.add_dependency(target)
embed = runner.new_copy_files_build_phase('Embed Foundation Extensions')
embed.symbol_dst_subfolder_spec = :plug_ins
embed.add_file_reference(target.product_reference, true)
  .settings = { 'ATTRIBUTES' => ['RemoveHeadersOnCopy'] }
# Before Flutter's "Thin Binary" script, or Xcode reports a dependency cycle.
runner.build_phases.delete(embed)
thin = runner.build_phases.index { |p| p.respond_to?(:name) && p.name == 'Thin Binary' }
runner.build_phases.insert(thin || runner.build_phases.size, embed)

attributes = project.root_object.attributes['TargetAttributes'] ||= {}
attributes[target.uuid] = { 'CreatedOnToolsVersion' => '27.0', 'DevelopmentTeam' => '365XF65394' }
project.save
puts "added #{NAME}"
