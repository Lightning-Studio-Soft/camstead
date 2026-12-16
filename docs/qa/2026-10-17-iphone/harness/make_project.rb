# A throwaway Xcode project with one UI test (AllowPrompts.swift) and no app
# of its own, signed for a real iPhone with the team's development
# certificate (2026-10-17 QA; from docs/qa/2026-10-11-ios-push/allow).
#   ruby make_project.rb <dir>
require 'xcodeproj'

dir = ARGV.fetch(0)
project = Xcodeproj::Project.new(File.join(dir, 'Allow.xcodeproj'))
target = project.new_target(:ui_test_bundle, 'AllowUITests', :ios, '15.0', nil, :swift)
target.add_file_references([project.main_group.new_reference(File.expand_path('AllowPrompts.swift', __dir__))])
target.build_configurations.each do |config|
  s = config.build_settings
  s['PRODUCT_BUNDLE_IDENTIFIER'] = 'com.mycamstead.qa.AllowUITests'
  s['GENERATE_INFOPLIST_FILE'] = 'YES'
  s['SWIFT_VERSION'] = '5.0'
  # Automatic: Xcode picks its managed wildcard profile (it refuses a
  # managed profile under manual signing).
  s['CODE_SIGN_STYLE'] = 'Automatic'
  s['DEVELOPMENT_TEAM'] = '365XF65394'
end
project.save
scheme = Xcodeproj::XCScheme.new
scheme.add_build_target(target)
scheme.add_test_target(target)
scheme.save_as(project.path, 'AllowUITests', true)
puts project.path
