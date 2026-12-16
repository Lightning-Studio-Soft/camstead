# A throwaway Xcode project with one UI test (AllowNotifications.swift) and
# no app of its own, so running it never reinstalls Camstead.
#   ruby make_project.rb <dir>   (CocoaPods' Ruby, see app/AGENTS.md → Traps)
require 'xcodeproj'

dir = ARGV.fetch(0)
project = Xcodeproj::Project.new(File.join(dir, 'Allow.xcodeproj'))
target = project.new_target(:ui_test_bundle, 'AllowUITests', :ios, '15.0', nil, :swift)
target.add_file_references([project.main_group.new_reference(File.expand_path('AllowNotifications.swift', __dir__))])
target.build_configurations.each do |config|
  s = config.build_settings
  s['PRODUCT_BUNDLE_IDENTIFIER'] = 'com.mycamstead.qa.AllowUITests'
  s['GENERATE_INFOPLIST_FILE'] = 'YES'
  s['SWIFT_VERSION'] = '5.0'
  s['CODE_SIGN_STYLE'] = 'Manual'
  s['CODE_SIGN_IDENTITY'] = '-'
end
project.save
scheme = Xcodeproj::XCScheme.new
scheme.add_build_target(target)
scheme.add_test_target(target)
scheme.save_as(project.path, 'AllowUITests', true)
puts project.path
